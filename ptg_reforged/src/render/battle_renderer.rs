use crate::assets::gamedata::GameDatabase;
use crate::assets::pak::PakArchive;
use crate::game::unit::{Faction, Stance, Unit};
use crate::game::world::{BattleWorld, CoverLevel, ISO_Y};
use crate::render::{RenderAssets, VisualFilterMode};
use crate::ui::loc;
use macroquad::prelude::*;

pub struct BattleCamera {
    pub x: f32, // world X (= visual X)
    pub y: f32, // world Y (converted to visual Y via * ISO_Y)
    pub zoom: f32,
    pub dragging: bool,
    pub last_mouse: Vec2,
}

/// Default battle zoom (screen pixels per world unit) when a battle starts or the camera is reset.
pub const DEFAULT_ZOOM: f32 = 1.45;

impl BattleCamera {
    pub fn new(x: f32, y: f32) -> Self {
        Self {
            x,
            y,
            zoom: DEFAULT_ZOOM,
            dragging: false,
            last_mouse: Vec2::ZERO,
        }
    }

    pub fn world_to_screen(&self, wx: f32, wy: f32) -> Vec2 {
        let sw = screen_width();
        let sh = screen_height();
        let vx = wx;
        let vy = wy * ISO_Y;
        let cvy = self.y * ISO_Y;
        vec2(
            (vx - self.x) * self.zoom + sw * 0.5,
            (vy - cvy) * self.zoom + sh * 0.5,
        )
    }

    pub fn screen_to_world(&self, sx: f32, sy: f32) -> Vec2 {
        let sw = screen_width();
        let sh = screen_height();
        let cvy = self.y * ISO_Y;
        let vx = (sx - sw * 0.5) / self.zoom + self.x;
        let vy = (sy - sh * 0.5) / self.zoom + cvy;
        vec2(vx, vy / ISO_Y)
    }

    pub fn update_controls(
        &mut self,
        dt: f32,
        min_x: f32,
        min_y: f32,
        max_x: f32,
        max_y: f32,
        target_locked: bool,
    ) {
        let pan_speed = 480.0 / self.zoom;
        if is_key_down(KeyCode::W) || (!target_locked && is_key_down(KeyCode::Up)) {
            self.y -= (pan_speed / ISO_Y) * dt;
        }
        if is_key_down(KeyCode::S) || (!target_locked && is_key_down(KeyCode::Down)) {
            self.y += (pan_speed / ISO_Y) * dt;
        }
        if is_key_down(KeyCode::A) || is_key_down(KeyCode::Left) {
            self.x -= pan_speed * dt;
        }
        if is_key_down(KeyCode::D) || is_key_down(KeyCode::Right) {
            self.x += pan_speed * dt;
        }

        let mpos = vec2(mouse_position().0, mouse_position().1);
        if is_mouse_button_pressed(MouseButton::Middle) {
            self.dragging = true;
            self.last_mouse = mpos;
        }
        if !is_mouse_button_down(MouseButton::Middle) {
            self.dragging = false;
        }
        if self.dragging {
            let delta = mpos - self.last_mouse;
            self.x -= delta.x / self.zoom;
            self.y -= (delta.y / self.zoom) / ISO_Y;
            self.last_mouse = mpos;
        }

        if !target_locked {
            let (_, wheel_y) = mouse_wheel();
            if wheel_y.abs() > 0.01 {
                let factor = if wheel_y > 0.0 { 1.14 } else { 1.0 / 1.14 };
                self.zoom *= factor;
            }
        }

        self.clamp_to_bounds(min_x, min_y, max_x, max_y);
    }

    /// Strictly clamps zoom and camera viewport edges inside `[min_x..max_x, min_y..max_y]`
    /// accounting for screen resolution, `ISO_Y`, top bar (46px), and bottom HUD (166px) so
    /// NO area outside the tactical map is ever visible!
    pub fn clamp_to_bounds(&mut self, min_x: f32, min_y: f32, max_x: f32, max_y: f32) {
        self.clamp_to_bounds_for_viewport(
            screen_width().max(320.0),
            screen_height().max(320.0),
            min_x,
            min_y,
            max_x,
            max_y,
        );
    }

    pub fn clamp_to_bounds_for_viewport(
        &mut self,
        sw: f32,
        sh: f32,
        min_x: f32,
        min_y: f32,
        max_x: f32,
        max_y: f32,
    ) {
        let map_w = (max_x - min_x).max(64.0);
        let map_h_vis = ((max_y - min_y).max(64.0)) * ISO_Y;
        let play_h = (sh - 46.0 - 166.0).max(120.0);
        // Never allow zooming out wider/taller than the tactical map itself!
        let min_zoom = (sw / map_w).max(play_h / map_h_vis).clamp(1.1, 4.5);
        self.zoom = self.zoom.clamp(min_zoom, 5.5);

        let half_w = (sw * 0.5) / self.zoom;
        let top_ext = ((sh * 0.5 - 46.0).max(0.0) / self.zoom) / ISO_Y;
        let bot_ext = ((sh * 0.5 - 166.0).max(0.0) / self.zoom) / ISO_Y;

        let cx_min = min_x + half_w;
        let cx_max = max_x - half_w;
        if cx_min <= cx_max {
            self.x = self.x.clamp(cx_min, cx_max);
        } else {
            self.x = (min_x + max_x) * 0.5;
        }

        let cy_min = min_y + top_ext;
        let cy_max = max_y - bot_ext;
        if cy_min <= cy_max {
            self.y = self.y.clamp(cy_min, cy_max);
        } else {
            self.y = (min_y + max_y) * 0.5;
        }
    }

    pub fn smooth_focus(&mut self, tx: f32, ty: f32, dt: f32) {
        let t = (dt * 6.0).min(1.0);
        self.x += (tx - self.x) * t;
        self.y += (ty - self.y) * t;
    }
}

pub struct CachedTerrainBatch {
    pub layer: u32,
    pub tex_path: String,
    pub is_water: bool,
    pub clamp_v: bool,
    pub mesh: Mesh,
}

pub struct TerrainRenderCache {
    pub level_name: String,
    pub batches: Vec<CachedTerrainBatch>,
    /// Pre-baked 3D terrain hillshade shadow & sunlit rim maps from the authentic `.tee` heightmap quadtree!
    /// Gives every trench, circular dugout pit, crater, and cliff real volumetric depth!
    pub relief_shadow_tex: Option<Texture2D>,
    pub relief_highlight_tex: Option<Texture2D>,
    pub relief_bounds: (f32, f32, f32, f32), // (min_x, min_vy, width, height_vis)
}

impl TerrainRenderCache {
    pub fn build(world: &BattleWorld, pak: &PakArchive, assets: &mut RenderAssets) -> Self {
        let mut batches = Vec::new();
        // IMPORTANT: Keep EXACT `.tee` file order (painter's order)!
        // `gm.layer` is a terrain property bitmask (water/trench/impassable), NOT a Z-sort key.
        for gm in &world.level.ground_meshes {
            if world.level.is_collision_or_meta_tex(gm.tex_id) {
                continue;
            }
            let Some(tex_path) = world.level.textures.get(gm.tex_id).cloned() else {
                continue;
            };
            let Some(spr) = assets.get_sprite(pak, &tex_path) else {
                continue;
            };
            let Some(tex) = spr.frames.first() else {
                continue;
            };
            // Always use `spr.orig_w / spr.orig_h` so 4x/8x HD PNG overrides in `assets_hd/overrides/`
            // tile at the EXACT same world scale as the original `.tc` terrain textures!
            let tw = spr.orig_w.max(1.0);
            let th = spr.orig_h.max(1.0);
            let clamp_v = spr.has_alpha_edge_v;
            let is_water = tex_path.to_ascii_lowercase().contains("water");
            let vertices: Vec<Vertex> = gm
                .vertices
                .iter()
                .map(|v| Vertex {
                    position: vec3(v.x as f32, v.y as f32 * ISO_Y, 0.0),
                    uv: vec2(v.u as f32 / tw, v.v as f32 / th),
                    color: WHITE.into(),
                    normal: vec4(0.0, 0.0, 1.0, 0.0),
                })
                .collect();
            batches.push(CachedTerrainBatch {
                layer: gm.layer,
                tex_path,
                is_water,
                clamp_v,
                mesh: Mesh {
                    vertices,
                    indices: gm.indices.clone(),
                    texture: Some(tex.clone()),
                },
            });
        }
        // Pre-bake authentic 3D terrain relief (NW directional hillshade + deep trench/pit cavity AO)
        // directly from the `.tee` quadtree heightfield once per level load!
        let min_x = world.level.min_x as f32;
        let max_x = world.level.max_x as f32;
        let min_vy = world.level.min_y as f32 * ISO_Y;
        let max_vy = world.level.max_y as f32 * ISO_Y;
        let span_w = (max_x - min_x).max(64.0);
        let span_h = (max_vy - min_vy).max(64.0);
        let (relief_shadow_tex, relief_highlight_tex) = if let Some(ref hm) = world.level.heightmap {
            let rw = ((span_w / 1.8).ceil() as usize).clamp(256, 1400);
            let rh = ((span_h / 1.8).ceil() as usize).clamp(256, 1400);
            let mut hbuf = vec![0.0f32; rw * rh];
            for y in 0..rh {
                let vy = min_vy + ((y as f32 + 0.5) / rh as f32) * span_h;
                let row = y * rw;
                for x in 0..rw {
                    let vx = min_x + ((x as f32 + 0.5) / rw as f32) * span_w;
                    hbuf[row + x] = hm.sample_visual(vx, vy);
                }
            }
            let max_xi = rw as isize - 1;
            let max_yi = rh as isize - 1;
            let (px_x, px_y) = (span_w / rw as f32, span_h / rh as f32);
            let at = |x: isize, y: isize| hbuf[y.clamp(0, max_yi) as usize * rw + x.clamp(0, max_xi) as usize];

            // Depth below the surrounding rim, but ONLY for genuinely enclosed depressions (trenches,
            // dugout pits, craters): at least 6 of 8 ring samples must be higher. Slope feet, cliffs and
            // dunes are excluded, so the overlay never smears blotches over hills or beaches.
            let rings: Vec<[(isize, isize); 8]> = [(18.0f32, 14.0f32), (30.0, 22.0), (44.0, 32.0)]
                .iter()
                .map(|&(rx, ry)| {
                    let (ax, ay) = (((rx / px_x).round() as isize).max(2), ((ry / px_y).round() as isize).max(2));
                    let (dx, dy) = (((rx * 0.72 / px_x).round() as isize).max(1), ((ry * 0.72 / px_y).round() as isize).max(1));
                    [(-ax, 0), (ax, 0), (0, -ay), (0, ay), (-dx, -dy), (dx, -dy), (-dx, dy), (dx, dy)]
                })
                .collect();
            let mut depth = vec![0.0f32; rw * rh];
            for y in 0..rh {
                for x in 0..rw {
                    let (xi, yi) = (x as isize, y as isize);
                    let h0 = hbuf[y * rw + x];
                    let mut best = 0.0f32;
                    for ring in &rings {
                        let (mut sum, mut higher) = (0.0f32, 0);
                        for &(ox, oy) in ring {
                            let h = at(xi + ox, yi + oy);
                            sum += h;
                            if h > h0 + 1.5 {
                                higher += 1;
                            }
                        }
                        if higher >= 6 {
                            best = best.max(sum * 0.125 - h0);
                        }
                    }
                    depth[y * rw + x] = best;
                }
            }

            // Pit/trench floor mask: the authored trench triangles of the nav mesh (flag 0x0200, vertices
            // already in visual space) match the painted pit floors exactly. Heightfield depressions alone
            // are NOT used for the outline: rocky ground is full of small hollows that turned into dark
            // spots. The heightfield only scales the shadow length by the real pit depth.
            let mut mask = vec![false; rw * rh];
            let nv = &world.level.nav_verts;
            for t in world.level.nav_tris.iter().filter(|t| t.terrain_type & 0x0200 != 0) {
                let (i0, i1, i2) = (t.v[0] as usize, t.v[1] as usize, t.v[2] as usize);
                if i0 >= nv.len() || i1 >= nv.len() || i2 >= nv.len() {
                    continue;
                }
                let tp = |q: (i16, i16)| ((q.0 as f32 - min_x) / px_x - 0.5, (q.1 as f32 - min_vy) / px_y - 0.5);
                let (p0, p1, p2) = (tp(nv[i0]), tp(nv[i1]), tp(nv[i2]));
                let area = (p1.0 - p0.0) * (p2.1 - p0.1) - (p2.0 - p0.0) * (p1.1 - p0.1);
                if area.abs() < 1e-4 {
                    continue;
                }
                let x0 = p0.0.min(p1.0).min(p2.0).floor().max(0.0) as usize;
                let x1 = (p0.0.max(p1.0).max(p2.0).ceil() as usize).min(rw - 1);
                let y0 = p0.1.min(p1.1).min(p2.1).floor().max(0.0) as usize;
                let y1 = (p0.1.max(p1.1).max(p2.1).ceil() as usize).min(rh - 1);
                for y in y0..=y1 {
                    for x in x0..=x1 {
                        let (fx, fy) = (x as f32, y as f32);
                        let w0 = ((p1.0 - fx) * (p2.1 - fy) - (p2.0 - fx) * (p1.1 - fy)) / area;
                        let w1 = ((p2.0 - fx) * (p0.1 - fy) - (p0.0 - fx) * (p2.1 - fy)) / area;
                        let w2 = 1.0 - w0 - w1;
                        if w0 >= -0.02 && w1 >= -0.02 && w2 >= -0.02 {
                            mask[y * rw + x] = true;
                        }
                    }
                }
            }
            // Grow the floor ~2 px so the shading reaches the painted rim stones (nav floors sit slightly inset).
            for _ in 0..((2.0 / px_x.min(px_y)).round() as usize).max(1) {
                let prev = mask.clone();
                for y in 1..rh - 1 {
                    for x in 1..rw - 1 {
                        let i = y * rw + x;
                        if !prev[i] && (prev[i - 1] || prev[i + 1] || prev[i - rw] || prev[i + rw]) {
                            mask[i] = true;
                        }
                    }
                }
            }
            let inside = |x: isize, y: isize| x >= 0 && y >= 0 && x <= max_xi && y <= max_yi && mask[y as usize * rw + x as usize];

            // Pre-fill RGB with neutral tint & alpha=0 so bilinear filtering has ZERO black-fringing!
            let mut sh_bytes = vec![0u8; rw * rh * 4];
            let mut hi_bytes = vec![0u8; rw * rh * 4];
            for px in sh_bytes.as_chunks_mut::<4>().0 {
                px.copy_from_slice(&[12, 10, 7, 0]);
            }
            for px in hi_bytes.as_chunks_mut::<4>().0 {
                px.copy_from_slice(&[255, 236, 196, 0]);
            }
            // Sun from the upper-left (matches the props' projected shadows, which fall to the lower right).
            let (sun_x, sun_y) = (-0.8f32, -0.6f32);
            let step = px_x.min(px_y).max(0.75);
            let to_tex = |vx: f32, vy: f32| ((vx / px_x).round() as isize, (vy / px_y).round() as isize);
            // Distance (view px) from a floor texel to the pit edge along a direction, up to `max`.
            let edge_dist = |xi: isize, yi: isize, dx: f32, dy: f32, max: f32| {
                let mut dist = step;
                while dist <= max {
                    let (ox, oy) = to_tex(dx * dist, dy * dist);
                    if !inside(xi + ox, yi + oy) {
                        return dist;
                    }
                    dist += step;
                }
                max + step
            };
            let dirs8: [(f32, f32); 8] = [
                (1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0),
                (0.707, 0.707), (-0.707, 0.707), (0.707, -0.707), (-0.707, -0.707),
            ];
            for y in 0..rh {
                for x in 0..rw {
                    let i = y * rw + x;
                    if !mask[i] {
                        continue;
                    }
                    let (xi, yi) = (x as isize, y as isize);
                    // Shadow cast by the sun-side wall: full near it, soft fade at the shadow's far edge.
                    // Length follows the real pit depth (a ~10-unit pit casts ~13 px).
                    let len = (depth[i].max(9.0) * 1.6).clamp(11.0, 22.0);
                    let ds = edge_dist(xi, yi, sun_x, sun_y, len);
                    let cast = 1.0 - ((ds - len * 0.55) / (len * 0.45)).clamp(0.0, 1.0);
                    // Ambient occlusion: whole floor a bit darker, more so close to any wall.
                    let near = dirs8.iter().map(|&(dx, dy)| edge_dist(xi, yi, dx, dy, 7.0)).fold(f32::MAX, f32::min);
                    let ao = 0.14 + (1.0 - (near / 7.0).clamp(0.0, 1.0)) * 0.16;
                    let shade = 1.0 - (1.0 - cast * 0.62) * (1.0 - ao);
                    sh_bytes[i * 4 + 3] = (shade.clamp(0.0, 0.72) * 255.0) as u8;
                    // Sunlit inner wall on the far (lower-right) side: thin warm band along that edge.
                    let dl = edge_dist(xi, yi, -sun_x, -sun_y, 4.0);
                    if dl <= 4.0 && cast < 0.3 {
                        hi_bytes[i * 4 + 3] = ((1.0 - dl / 4.5) * 0.30 * 255.0) as u8;
                    }
                }
            }
            let stex = Texture2D::from_image(&Image {
                bytes: sh_bytes,
                width: rw as u16,
                height: rh as u16,
            });
            stex.set_filter(FilterMode::Linear);
            let htex = Texture2D::from_image(&Image {
                bytes: hi_bytes,
                width: rw as u16,
                height: rh as u16,
            });
            htex.set_filter(FilterMode::Linear);
            (Some(stex), Some(htex))
        } else {
            (None, None)
        };

        Self {
            level_name: world.level.filename.clone(),
            batches,
            relief_shadow_tex,
            relief_highlight_tex,
            relief_bounds: (min_x, min_vy, span_w, span_h),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TheaterWeather {
    SunDust,  // Mediterranean / Sicily / Southern Italy
    RainMist, // Normandy / Coastal Overlord
    Snow,     // Monte Cassino / Ardennes / Bastogne / Remagen Winter
}

fn theater_atmosphere(level_filename: &str) -> (Vec3, TheaterWeather) {
    let f = level_filename.to_ascii_lowercase();
    if f.starts_with("sp5_")
        || f.starts_with("sp11_")
        || f.starts_with("sp12_")
        || f.starts_with("mp5_")
        || f.starts_with("mp10_")
        || f.starts_with("mp11_")
        || f.starts_with("mp12_")
    {
        (vec3(0.95, 0.98, 1.06), TheaterWeather::Snow)
    } else if f.starts_with("sp8_")
        || f.starts_with("sp9_")
        || f.starts_with("sp10_")
        || f.starts_with("sp13_")
        || f.starts_with("sp14_")
        || f.starts_with("mp7_")
        || f.starts_with("mp8_")
        || f.starts_with("mp9_")
    {
        (vec3(0.96, 1.00, 1.02), TheaterWeather::RainMist)
    } else {
        // Warm sunlit Mediterranean / Sicily golden tint
        (vec3(1.05, 1.01, 0.94), TheaterWeather::SunDust)
    }
}

/// Collects up to 4 brightest live combat light sources (explosions, muzzle flashes, rockets) for the HD shader!
fn collect_combat_lights(world: &BattleWorld) -> [([f32; 4], [f32; 3]); 4] {
    let mut cands: Vec<(f32, [f32; 4], [f32; 3])> = Vec::new();
    for ex in &world.explosions {
        let t = 1.0 - (ex.timer / ex.max_time).clamp(0.0, 1.0);
        let intensity = ((1.0 - t) * 1.45).clamp(0.0, 1.5);
        if intensity > 0.05 {
            cands.push((
                intensity * ex.max_radius,
                [ex.x, ex.y * ISO_Y, (ex.max_radius * 3.4).clamp(110.0, 290.0), intensity],
                [1.0, 0.56, 0.16],
            ));
        }
    }
    for mf in &world.muzzle_flashes {
        let a = (mf.timer / mf.max_time).clamp(0.0, 1.0);
        let intensity = if mf.is_flame { a * 1.2 } else { a * 0.95 };
        if intensity > 0.05 {
            cands.push((
                intensity * 100.0,
                [mf.x, mf.y * ISO_Y, if mf.is_flame { 155.0 } else { 115.0 }, intensity],
                if mf.is_flame { [1.0, 0.45, 0.10] } else { [1.0, 0.82, 0.36] },
            ));
        }
    }
    for proj in &world.projectiles {
        if !proj.is_arc {
            let p = 1.0 - (proj.timer / proj.max_time).clamp(0.0, 1.0);
            let gx = proj.x0 + (proj.x1 - proj.x0) * p;
            let gy = proj.y0 + (proj.y1 - proj.y0) * p;
            cands.push((
                55.0,
                [gx, gy * ISO_Y, 88.0, 0.65],
                [1.0, 0.54, 0.16],
            ));
        }
    }
    cands.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    let mut out = [([0.0f32; 4], [0.0f32; 3]); 4];
    for (i, (_, lp, lc)) in cands.into_iter().take(4).enumerate() {
        out[i] = (lp, lc);
    }
    out
}

/// Builds / updates the silky-smooth bilinear GPU Fog of War texture (2-pass 3x3 Gaussian blur on alpha, 1 draw call!).
fn ensure_smooth_world_fow(world: &BattleWorld, assets: &mut RenderAssets) {
    if assets.world_fow_tex.is_some() && assets.world_fow_version == world.fow_version {
        return;
    }
    let w = world.fow_w;
    let h = world.fow_h;
    if w == 0 || h == 0 {
        return;
    }
    let mut a_cur: Vec<f32> = (0..w * h)
        .map(|i| {
            if world.fow_visible[i] {
                0.0
            } else if world.fow_explored[i] {
                92.0
            } else {
                186.0
            }
        })
        .collect();
    let mut a_tmp = vec![0.0f32; w * h];
    for _ in 0..2 {
        for y in 0..h {
            for x in 0..w {
                let mut sum = 0.0f32;
                let mut wsum = 0.0f32;
                for dy in -1isize..=1 {
                    let ny = (y as isize + dy).clamp(0, h as isize - 1) as usize;
                    for dx in -1isize..=1 {
                        let nx = (x as isize + dx).clamp(0, w as isize - 1) as usize;
                        let kw = if dx == 0 && dy == 0 {
                            4.0
                        } else if dx == 0 || dy == 0 {
                            2.0
                        } else {
                            1.0
                        };
                        sum += a_cur[ny * w + nx] * kw;
                        wsum += kw;
                    }
                }
                a_tmp[y * w + x] = sum / wsum;
            }
        }
        std::mem::swap(&mut a_cur, &mut a_tmp);
    }
    let mut bytes = vec![0u8; w * h * 4];
    for (px, a) in bytes.as_chunks_mut::<4>().0.iter_mut().zip(a_cur.iter()) {
        px[0] = 10;
        px[1] = 15;
        px[2] = 13;
        px[3] = a.clamp(0.0, 220.0) as u8;
    }
    let img = Image {
        bytes,
        width: w as u16,
        height: h as u16,
    };
    if let Some(ref tex) = assets.world_fow_tex {
        tex.update(&img);
    } else {
        let tex = Texture2D::from_image(&img);
        tex.set_filter(FilterMode::Linear);
        assets.world_fow_tex = Some(tex);
    }
    assets.world_fow_version = world.fow_version;
}

/// Draws subtle deterministic atmospheric weather particles (snow / drizzle / sunlit dust) + WWII edge vignette.
fn draw_atmosphere_and_vignette(weather: TheaterWeather, now: f32, sw: f32, sh: f32) {
    let play_top = 46.0;
    let play_h = (sh - 166.0 - play_top).max(100.0);

    match weather {
        TheaterWeather::Snow => {
            for i in 0..56usize {
                let fi = i as f32;
                let seed1 = (fi * 127.1).sin().abs();
                let seed2 = (fi * 311.7).sin().abs();
                let spd = 22.0 + seed1 * 34.0;
                let y = play_top + ((seed2 * play_h + now * spd) % play_h);
                let sway = (now * (0.9 + seed1) + fi).sin() * 24.0;
                let x = ((seed1 * sw + now * 16.0 + sway).rem_euclid(sw)).clamp(0.0, sw);
                let sz = 1.4 + seed2 * 2.0;
                draw_circle(x, y, sz, Color::new(0.95, 0.97, 1.0, 0.34 + seed1 * 0.28));
            }
        }
        TheaterWeather::RainMist => {
            for i in 0..44usize {
                let fi = i as f32;
                let seed1 = (fi * 91.3).sin().abs();
                let seed2 = (fi * 269.5).sin().abs();
                let spd = 280.0 + seed1 * 180.0;
                let y = play_top + ((seed2 * play_h + now * spd) % play_h);
                let x = ((seed1 * sw - now * 65.0).rem_euclid(sw)).clamp(0.0, sw);
                draw_line(
                    x,
                    y,
                    x - 4.0,
                    y + 13.0,
                    1.0,
                    Color::new(0.76, 0.84, 0.90, 0.16 + seed2 * 0.12),
                );
            }
        }
        TheaterWeather::SunDust => {
            for i in 0..28usize {
                let fi = i as f32;
                let seed1 = (fi * 173.7).sin().abs();
                let seed2 = (fi * 419.3).sin().abs();
                let x = ((seed1 * sw + now * (8.0 + seed2 * 10.0)).rem_euclid(sw)).clamp(0.0, sw);
                let y = play_top + ((seed2 * play_h + (now * 0.5 + fi).sin() * 18.0).rem_euclid(play_h));
                let pulse = 0.45 + 0.55 * (now * 1.4 + fi).sin().abs();
                draw_circle(x, y, 1.2 + seed1 * 1.4, Color::new(1.0, 0.92, 0.70, 0.16 * pulse));
            }
        }
    }

    // Subtle filmic WWII corner/edge vignette framing the battlefield
    let edge = 56.0;
    let vc = Color::new(0.02, 0.02, 0.01, 0.18);
    draw_rectangle(0.0, play_top, sw, 18.0, vc);
    draw_rectangle(0.0, play_top + play_h - 18.0, sw, 18.0, vc);
    draw_rectangle(0.0, play_top, edge * 0.45, play_h, Color::new(0.02, 0.02, 0.01, 0.14));
    draw_rectangle(sw - edge * 0.45, play_top, edge * 0.45, play_h, Color::new(0.02, 0.02, 0.01, 0.14));
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ActionMode {
    Move,
    Fire,
    Watch,
}

/// Authentic Pathway to Glory 2-step Target Lock (`id_0119`, `id_0120`, `id_0130`):
/// 1st click locks target -> Up/Down arrows (or Wheel / click arrows) adjust AP spent for higher accuracy -> 2nd click fires!
#[derive(Clone, Debug)]
pub struct TargetLock {
    pub shooter_idx: usize,
    pub target_unit: Option<usize>,
    pub target_x: f32,
    pub target_y: f32,
    pub spend_ap: i32,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LockUiAction {
    None,
    IncreaseAp,
    DecreaseAp,
    ConfirmFire,
    Cancel,
}

/// Maps hit probability (0..1) to authentic Pathway to Glory accuracy gradient: Red -> Yellow -> Bright Green!
fn accuracy_gradient_color(chance: f32, alpha: f32) -> Color {
    let t = ((chance - 0.15) / 0.72).clamp(0.0, 1.0);
    if t < 0.5 {
        let k = t * 2.0;
        Color::new(0.98, 0.20 + k * 0.72, 0.14, alpha)
    } else {
        let k = (t - 0.5) * 2.0;
        Color::new(0.98 - k * 0.78, 0.92 + k * 0.06, 0.14 + k * 0.24, alpha)
    }
}

fn draw_iso_cone(
    cx: f32,
    cy: f32,
    center_ang: f32,
    half_ang: f32,
    range: f32,
    segs: usize,
    line_w: f32,
    fill_col: Color,
    edge_col: Color,
) {
    let origin = vec2(cx, cy * ISO_Y);
    let mut prev = vec2(
        cx + (center_ang - half_ang).cos() * range,
        (cy + (center_ang - half_ang).sin() * range) * ISO_Y,
    );
    draw_line(origin.x, origin.y, prev.x, prev.y, line_w, edge_col);
    for s in 1..=segs {
        let a = (center_ang - half_ang) + (2.0 * half_ang) * (s as f32 / segs as f32);
        let cur = vec2(cx + a.cos() * range, (cy + a.sin() * range) * ISO_Y);
        if fill_col.a > 0.001 {
            draw_triangle(origin, prev, cur, fill_col);
        }
        draw_line(prev.x, prev.y, cur.x, cur.y, line_w, edge_col);
        prev = cur;
    }
    draw_line(origin.x, origin.y, prev.x, prev.y, line_w, edge_col);
}

fn draw_world_cursor_sprite(
    assets: &mut RenderAssets,
    pak: &PakArchive,
    path: &str,
    wx: f32,
    wy_vis: f32,
    tint: Color,
    scale: f32,
) -> bool {
    if let Some((tex, ow, oh)) = assets
        .get_sprite(pak, path)
        .and_then(|s| s.frames.first().map(|t| (t.clone(), s.orig_w, s.orig_h)))
    {
        let dw = ow * scale;
        let dh = oh * scale;
        assets.bind_hd_shader_ex(&tex, false, false, 0.0);
        draw_texture_ex(
            &tex,
            wx - dw * 0.5,
            wy_vis - dh * 0.5,
            tint,
            DrawTextureParams {
                dest_size: Some(vec2(dw, dh)),
                ..Default::default()
            },
        );
        assets.unbind_shader();
        true
    } else {
        false
    }
}

pub fn render_battlefield(
    world: &BattleWorld,
    terrain: &TerrainRenderCache,
    cam: &BattleCamera,
    pak: &PakArchive,
    db: &GameDatabase,
    assets: &mut RenderAssets,
    action_mode: ActionMode,
    target_lock: Option<&TargetLock>,
    hover_world: Vec2,
    hover_unit: Option<usize>,
    mouse_in_hud: bool,
) -> LockUiAction {
    let sw = screen_width();
    let sh = screen_height();
    let now = get_time() as f32;
    let cam_vy = cam.y * ISO_Y;

    // Subtle procedural camera shake on explosions, tank cannons & artillery barrages
    let shake_amp = (world.camera_shake * world.camera_shake) * 6.5;
    let shake_x = if shake_amp > 0.05 {
        (now * 57.0).sin() * shake_amp
    } else {
        0.0
    };
    let shake_y = if shake_amp > 0.05 {
        (now * 49.0 + 1.3).cos() * shake_amp
    } else {
        0.0
    };

    // Keep camera shake inside tactical map bounds so explosions never expose out-of-bounds skirt!
    let half_w_vis = (sw * 0.5) / cam.zoom;
    let top_vis = (sh * 0.5 - 46.0).max(0.0) / cam.zoom;
    let bot_vis = (sh * 0.5 - 166.0).max(0.0) / cam.zoom;
    let b_min_x = world.level.min_x as f32;
    let b_max_x = world.level.max_x as f32;
    let b_min_vy = world.level.min_y as f32 * ISO_Y;
    let b_max_vy = world.level.max_y as f32 * ISO_Y;
    let target_x = if b_min_x + half_w_vis <= b_max_x - half_w_vis {
        (cam.x + shake_x).clamp(b_min_x + half_w_vis, b_max_x - half_w_vis)
    } else {
        (b_min_x + b_max_x) * 0.5
    };
    let target_vy = if b_min_vy + top_vis <= b_max_vy - bot_vis {
        (cam_vy + shake_y).clamp(b_min_vy + top_vis, b_max_vy - bot_vis)
    } else {
        (b_min_vy + b_max_vy) * 0.5
    };

    let mq_cam = Camera2D {
        target: vec2(target_x, target_vy),
        zoom: vec2(2.0 * cam.zoom / sw, 2.0 * cam.zoom / sh),
        ..Default::default()
    };
    set_camera(&mq_cam);

    // Generous frustum margins so giant props (`castle_1a` 499x313, `hotel_part1_00`, `remagen/bridge/arch` 203x488, `dam_1`)
    // NEVER pop out visibly mid-screen!
    let view_half_w = sw * 0.5 / cam.zoom + 340.0;
    let view_half_h = sh * 0.5 / cam.zoom + 360.0;

    // Upload per-frame theater lighting + up to 4 real-time combat point lights to the 2.5D HD Remaster shader!
    let (sun_tint, weather) = theater_atmosphere(&world.level.filename);
    let combat_lights = collect_combat_lights(world);
    assets.set_frame_lighting(now, sun_tint, &combat_lights);

    // 1) Draw original `.tee` textured triangle terrain meshes in EXACT painter's order
    //    with 2.5D HD Remaster Shader (clamping V on all 34 alpha-feathered road/shore/grass edges to prevent 1px seam stripes!)
    for batch in &terrain.batches {
        if let Some(ref tex) = batch.mesh.texture {
            assets.bind_hd_shader_full(
                tex,
                true,
                !batch.clamp_v,
                batch.is_water,
                if batch.is_water { 0.06 } else if dbg_env("PTG_DBG_NO_BUMP") { 0.0 } else { 0.30 },
                1.0,
            );
            draw_mesh(&batch.mesh);
        }
    }
    assets.unbind_shader();

    // 1B) Authentic 3D Terrain Heightfield Relief (deep sunken trench/dugout shadows + sunlit rims from `.tee` quadtree!)
    {
        let (rx, ry, rw, rh) = terrain.relief_bounds;
        if let Some(stex) = terrain.relief_shadow_tex.as_ref().filter(|_| !dbg_env("PTG_DBG_NO_RELIEF")) {
            draw_texture_ex(
                stex,
                rx,
                ry,
                WHITE,
                DrawTextureParams {
                    dest_size: Some(vec2(rw, rh)),
                    ..Default::default()
                },
            );
        }
        if let Some(htex) = terrain.relief_highlight_tex.as_ref().filter(|_| !dbg_env("PTG_DBG_NO_RELIEF")) {
            draw_texture_ex(
                htex,
                rx,
                ry,
                WHITE,
                DrawTextureParams {
                    dest_size: Some(vec2(rw, rh)),
                    ..Default::default()
                },
            );
        }
    }

    // 1C) Tactical perimeter matte outside `[min_x..max_x, min_y..max_y]` drawn BEFORE overhanging border props
    //     so decorative terrain skirts are masked cleanly WITHOUT slicing 160 overhanging trees/roofs in half!
    {
        let pad = 4096.0;
        let matte = Color::new(0.04, 0.04, 0.03, 1.0);
        let bw = (b_max_x - b_min_x).max(1.0);
        let bh = (b_max_vy - b_min_vy).max(1.0);
        draw_rectangle(b_min_x - pad, b_min_vy - pad, pad, bh + pad * 2.0, matte);
        draw_rectangle(b_max_x, b_min_vy - pad, pad, bh + pad * 2.0, matte);
        draw_rectangle(b_min_x, b_min_vy - pad, bw, pad, matte);
        draw_rectangle(b_min_x, b_max_vy, bw, pad, matte);
        draw_rectangle_lines(
            b_min_x,
            b_min_vy,
            bw,
            bh,
            2.0 / cam.zoom.max(1.0),
            Color::new(0.55, 0.50, 0.36, 0.65),
        );
    }

    // 2) Draw dynamic blast craters at visual `(c.x, c.y * ISO_Y)`
    for c in &world.craters {
        let vy = c.y * ISO_Y;
        if (c.x - cam.x).abs() > view_half_w || (vy - cam_vy).abs() > view_half_h {
            continue;
        }
        let path = format!("textures/dist-crater-{}.tc", c.tex_idx);
        if let Some((tex, _, _)) = assets
            .get_sprite(pak, &path)
            .and_then(|s| s.frames.first().map(|t| (t.clone(), s.orig_w, s.orig_h)))
        {
            assets.bind_hd_shader(&tex, false);
            let sz_w = c.radius * 2.2;
            let sz_h = sz_w * ISO_Y;
            draw_texture_ex(
                &tex,
                c.x - sz_w * 0.5,
                vy - sz_h * 0.5,
                WHITE,
                DrawTextureParams {
                    dest_size: Some(vec2(sz_w, sz_h)),
                    ..Default::default()
                },
            );
            assets.unbind_shader();
        } else {
            draw_ellipse(c.x, vy, c.radius, c.radius * ISO_Y, 0.0, Color::new(0.12, 0.1, 0.08, 0.72));
        }
    }

    // 2B) Blood on the ground (under units, over terrain & craters)
    draw_blood_decals(world, cam.x, cam_vy, view_half_w, view_half_h);

    // 2C) Contact shadow (ambient occlusion) hugging the base of buildings, walls and props.
    if assets.filter_mode == VisualFilterMode::Hd4xXbr {
        draw_contact_ao(world, cam.x, cam_vy, view_half_w, view_half_h);
    }

    // 3A) Enemy Vision & Interrupt Cones (for spotted enemies — authentic PtG tactical awareness!)
    let viewer_fac = world.view_faction();
    let lw_base = 1.4 / cam.zoom.max(1.0);
    for (ei, eu) in world.units.iter().enumerate() {
        if !eu.alive || eu.mounted_in.is_some() || eu.faction == viewer_fac || !eu.spotted {
            continue;
        }
        let vy = eu.y * ISO_Y;
        if (eu.x - cam.x).abs() > view_half_w + 300.0 || (vy - cam_vy).abs() > view_half_h + 300.0 {
            continue;
        }
        let is_inspected = hover_unit == Some(ei)
            || target_lock.and_then(|tl| tl.target_unit) == Some(ei);
        let (ow_center, ow_half, ow_range) = eu.overwatch_cone();
        if eu.can_overwatch(db) || is_inspected {
            let fill_a = if is_inspected { 0.16 } else { 0.065 };
            let edge_a = if is_inspected { 0.72 } else { 0.28 };
            draw_iso_cone(
                eu.x,
                eu.y,
                ow_center,
                ow_half,
                ow_range,
                12,
                lw_base,
                Color::new(0.96, 0.20, 0.16, fill_a),
                Color::new(1.0, 0.30, 0.22, edge_a),
            );
        }
        // When hovering or locking onto an enemy, ALSO show their wider frontal vision arc (450px, ±72°)!
        if is_inspected {
            draw_iso_cone(
                eu.x,
                eu.y,
                eu.watch_angle_rad(),
                72.0f32.to_radians(),
                360.0,
                16,
                1.1 / cam.zoom.max(1.0),
                Color::new(1.0, 0.52, 0.12, 0.045),
                Color::new(1.0, 0.58, 0.20, 0.42),
            );
        }
    }

    // 3B) Authentic Animated Selection Ring (`sprites/ring.tc` 21f / `sprites/ring2.tc` 11f),
    // Weapon/Grenade Reach Circle & Blue Allied Interrupt Cone (`id_0145`) UNDER units!
    if let Some(sel_i) = world.selected_unit {
        if let Some(su) = world.units.get(sel_i) {
            if su.alive {
                let svy = su.y * ISO_Y;
                let ring_path = if su.is_vehicle {
                    "sprites/ring2.tc"
                } else {
                    "sprites/ring.tc"
                };
                if let Some((rtex, rw, rh)) = assets.get_sprite(pak, ring_path).and_then(|s| {
                    if s.frames.is_empty() {
                        None
                    } else {
                        let fidx = ((now * 16.0) as usize) % s.frames.len();
                        Some((s.frames[fidx].clone(), s.orig_w, s.orig_h))
                    }
                }) {
                    assets.bind_hd_shader_ex(&rtex, false, false, 0.0);
                    draw_texture_ex(
                        &rtex,
                        su.x - rw * 0.5,
                        svy - rh * 0.5 + 1.0,
                        Color::new(1.0, 0.94, 0.45, 0.92),
                        DrawTextureParams::default(),
                    );
                    assets.unbind_shader();
                } else {
                    let pulse = (now * 4.5).sin() * 1.6;
                    let rx = if su.is_vehicle { 28.0 } else { 14.0 } + pulse * 0.5;
                    draw_ellipse_lines(
                        su.x,
                        svy,
                        rx,
                        rx * ISO_Y,
                        0.0,
                        2.0 / cam.zoom.max(1.0),
                        Color::new(1.0, 0.88, 0.25, 0.95),
                    );
                }

                // Always show weapon/grenade max range radius when firing, locking, hovering enemy,
                // OR equipping short-range/special gear (grenade, AT grenade, flamethrower, pistol, medikit, bazooka)!
                if let Some(wdef) = su.active_weapon_def(db) {
                    let hover_is_enemy = hover_unit
                        .map(|hi| world.units[hi].faction != su.faction && world.units[hi].alive)
                        .unwrap_or(false);
                    let is_special_range = matches!(
                        wdef.category.as_str(),
                        "grenade" | "heavygrenade" | "flamethrower" | "pistol" | "medikit" | "rocketlauncherheavy"
                    );
                    let show_range = action_mode == ActionMode::Fire
                        || target_lock.is_some()
                        || hover_is_enemy
                        || is_special_range;
                    let r = wdef.max_world_range();
                    if show_range && r < 2000.0 {
                        let (fill_c, ring_c) = if wdef.category == "medikit" {
                            (Color::new(0.20, 0.90, 0.40, 0.05), Color::new(0.28, 0.95, 0.48, 0.55))
                        } else if wdef.blast_radius > 0.0 || wdef.category == "flamethrower" {
                            (Color::new(1.0, 0.56, 0.14, 0.045), Color::new(1.0, 0.68, 0.22, 0.62))
                        } else {
                            (Color::new(1.0, 0.35, 0.25, 0.025), Color::new(1.0, 0.44, 0.30, 0.46))
                        };
                        draw_ellipse(su.x, svy, r, r * ISO_Y, 0.0, fill_c);
                        draw_ellipse_lines(su.x, svy, r, r * ISO_Y, 0.0, 1.6 / cam.zoom.max(1.0), ring_c);
                        // 4 cardinal range ticks so reach edge is unmistakable
                        let tk = 6.0;
                        draw_line(su.x + r - tk, svy, su.x + r + tk, svy, 1.6 / cam.zoom.max(1.0), ring_c);
                        draw_line(su.x - r - tk, svy, su.x - r + tk, svy, 1.6 / cam.zoom.max(1.0), ring_c);
                        draw_line(su.x, svy + r * ISO_Y - tk * ISO_Y, su.x, svy + r * ISO_Y + tk * ISO_Y, 1.6 / cam.zoom.max(1.0), ring_c);
                        draw_line(su.x, svy - r * ISO_Y - tk * ISO_Y, su.x, svy - r * ISO_Y + tk * ISO_Y, 1.6 / cam.zoom.max(1.0), ring_c);
                    }
                }

                // Authentic Blue Allied Interrupt / Overwatch Cone (`id_0145`)
                if action_mode != ActionMode::Fire
                    && target_lock.is_none()
                    && (su.can_overwatch(db) || action_mode == ActionMode::Watch)
                {
                    let (mut center, half_ang, range) = su.overwatch_cone();
                    if action_mode == ActionMode::Watch && !mouse_in_hud {
                        let dx = hover_world.x - su.x;
                        let dy = hover_world.y - su.y;
                        if dx * dx + dy * dy > 4.0 {
                            center = dy.atan2(dx);
                        }
                    }
                    let fill_col = if action_mode == ActionMode::Watch {
                        Color::new(0.22, 0.68, 1.0, 0.18)
                    } else {
                        Color::new(0.22, 0.64, 1.0, 0.09)
                    };
                    let edge_col = if action_mode == ActionMode::Watch {
                        Color::new(0.38, 0.84, 1.0, 0.80)
                    } else {
                        Color::new(0.32, 0.76, 1.0, 0.38)
                    };
                    draw_iso_cone(su.x, su.y, center, half_ang, range, 12, lw_base, fill_col, edge_col);
                }
            }
        }
    }

    // 3C) Sector Hotspots / Rally Points (`misc/mission_hotspot_object`) with authentic flags!
    for (hi, hs) in world.hotspots.iter().enumerate() {
        let hvy = hs.y * ISO_Y;
        if (hs.x - cam.x).abs() > view_half_w + 80.0 || (hvy - cam_vy).abs() > view_half_h + 80.0 {
            continue;
        }
        let (ring_col, fill_col, flag_eob) = match hs.owner {
            Some(Faction::Allies) => (
                Color::new(0.28, 0.72, 1.0, 0.85),
                Color::new(0.20, 0.56, 0.96, 0.14),
                Some("sprites/export/very_common/vc_decorations_man/us_flag.eob"),
            ),
            Some(Faction::Axis) => (
                Color::new(0.96, 0.28, 0.22, 0.85),
                Color::new(0.92, 0.22, 0.18, 0.14),
                Some("sprites/export/very_common/vc_decorations_man/ger_flag.eob"),
            ),
            None => (
                Color::new(0.95, 0.84, 0.36, 0.80),
                Color::new(0.95, 0.84, 0.36, 0.10),
                None,
            ),
        };
        draw_ellipse(hs.x, hvy, 46.0, 46.0 * ISO_Y, 0.0, fill_col);
        draw_ellipse_lines(hs.x, hvy, 46.0, 46.0 * ISO_Y, 0.0, 1.8 / cam.zoom.max(1.0), ring_col);
        if let Some(feob) = flag_eob {
            if let Some((tcp, ox, oy)) = assets.get_eob(pak, feob).and_then(|e| e.resolve_anim("idle")) {
                if let Some((tex, ow, oh)) = assets.get_sprite(pak, &tcp).and_then(|s| {
                    if s.frames.is_empty() {
                        None
                    } else {
                        let fidx = ((now * 7.0) as usize + hi) % s.frames.len();
                        Some((s.frames[fidx].clone(), s.orig_w, s.orig_h))
                    }
                }) {
                    assets.bind_hd_shader(&tex, false);
                    draw_texture_ex(
                        &tex,
                        hs.x - ow * 0.5 + ox,
                        hvy - oh * 0.5 + oy,
                        WHITE,
                        DrawTextureParams::default(),
                    );
                    assets.unbind_shader();
                }
            }
        }
    }

    // 3D) Extraction / Objective Zone (e.g. SP7 Escape & SP9 Sneak Through!)
    if let Some((x0, y0, x1, y1)) = world.extraction_zone {
        let pulse = 0.6 + (now * 4.0).sin().abs() * 0.4;
        let rx = x0;
        let ry = y0 * ISO_Y;
        let rw = (x1 - x0).max(20.0);
        let rh = ((y1 - y0) * ISO_Y).max(20.0);
        draw_rectangle(rx, ry, rw, rh, Color::new(0.22, 0.90, 0.38, 0.14 * pulse));
        draw_rectangle_lines(rx, ry, rw, rh, 2.2 / cam.zoom.max(1.0), Color::new(0.32, 0.98, 0.46, 0.88 * pulse));
    }

    // 3E) Incoming Artillery target markers on ground
    for art in &world.pending_artillery {
        let avy = art.y * ISO_Y;
        let pulse = 0.65 + (now * 8.0).sin().abs() * 0.35;
        draw_ellipse(art.x, avy, 45.0, 45.0 * ISO_Y, 0.0, Color::new(1.0, 0.18, 0.10, 0.14 * pulse));
        draw_ellipse_lines(art.x, avy, 45.0, 45.0 * ISO_Y, 0.0, 2.0 / cam.zoom.max(1.0), Color::new(1.0, 0.32, 0.18, 0.85 * pulse));
        draw_world_cursor_sprite(assets, pak, "sprites/cursors/kursor_airstrike.tc", art.x, avy, WHITE, 0.9);
    }

    // 4) Y-Sorted 2.5D Isometric Depth Pass (all MapProps + all visible Units!)
    //    - Enterable buildings/bunkers (`has_interior`) automatically swap to their authentic roof-off
    //      `*in.tc` interior sprite whenever a visible unit or cursor is inside!
    //    - Elevated structures (`p.z > 0`, e.g. Remagen bridge arch z=35) draw at true Z elevation!
    //    - Tall props occluding a visible soldier behind them smoothly turn translucent!
    let viewer = world.view_faction();
    let mut open_interiors: Vec<u16> = Vec::new();
    for u in &world.units {
        if !u.alive || u.mounted_in.is_some() || (u.faction != viewer && !u.spotted) {
            continue;
        }
        let oid = world.nav_obj_id_at(u.x, u.y);
        if oid != 0 && !open_interiors.contains(&oid) {
            open_interiors.push(oid);
        }
    }
    if !mouse_in_hud && world.is_world_visible(hover_world.x, hover_world.y) {
        let h_oid = world.nav_obj_id_at(hover_world.x, hover_world.y);
        if h_oid != 0 && !open_interiors.contains(&h_oid) {
            open_interiors.push(h_oid);
        }
    }

    // Collect visible living units once for fast tall-prop occlusion checks
    let vis_units: Vec<(f32, f32, f32)> = world
        .units
        .iter()
        .filter(|u| u.alive && !u.mounted_in.is_some() && (u.faction == viewer || u.spotted))
        .map(|u| (u.x, u.y, u.y * ISO_Y))
        .collect();

    enum RenderItem {
        Prop(usize, bool), // (prop_idx, show_interior)
        Unit(usize),
    }
    let mut items: Vec<(f32, RenderItem)> = Vec::with_capacity(world.props.len() + world.units.len());
    for (i, p) in world.props.iter().enumerate() {
        let vy = p.y * ISO_Y;
        if (p.x - cam.x).abs() > view_half_w || (vy - cam_vy).abs() > view_half_h {
            continue;
        }
        let show_in = p.has_interior && !p.destroyed && open_interiors.contains(&p.instance_id);
        let sort_y = if show_in {
            // Sort open-interior floor/walls strictly north of the building's northernmost footprint
            // so soldiers inside large rooms (122..267px tall bunkers/churches/stations) are NEVER buried!
            let north_y = p
                .cover_polys
                .iter()
                .flat_map(|(pts, _, _)| pts.iter().map(|&(_, py)| py))
                .fold(f32::MAX, f32::min);
            if north_y.is_finite() {
                north_y.min(p.y - 48.0) - 6.0
            } else {
                p.y - 140.0
            }
        } else if p.is_overhead {
            // Genuine walk-under overhead structures (Remagen 488px arch, camo nets) sort ABOVE ground units!
            p.y + 190.0
        } else {
            p.y
        };
        items.push((sort_y, RenderItem::Prop(i, show_in)));
    }
    for (i, u) in world.units.iter().enumerate() {
        if u.mounted_in.is_some() {
            continue;
        }
        if u.faction != viewer && !u.spotted && u.alive {
            continue;
        }
        // Enemy corpses only show once the viewer has actually seen them (no fog-of-war kill leaks).
        if !u.alive && u.faction != viewer && !u.corpse_seen[viewer.idx()] {
            continue;
        }
        let vy = u.y * ISO_Y;
        if (u.x - cam.x).abs() > view_half_w || (vy - cam_vy).abs() > view_half_h {
            continue;
        }
        items.push((u.y + 1.0, RenderItem::Unit(i)));
    }
    items.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));

    for (item_sort_y, item) in items {
        match item {
            RenderItem::Prop(pi, show_in) => {
                let p = &world.props[pi];
                let vy = p.y * ISO_Y;
                let resolved = assets
                    .get_eob(pak, &p.eob_path)
                    .and_then(|e| e.resolve_prop_stage_ex(p.hp, p.max_hp, p.destroyed, show_in));
                if let Some((tcp, ox, oy)) = resolved {
                    if let Some((tex, ow, oh, sprite_feet)) = assets.get_sprite(pak, &tcp).and_then(|s| {
                        if s.frames.is_empty() {
                            None
                        } else {
                            let fidx = if s.frames.len() > 1 {
                                ((now * 7.0) as usize + pi) % s.frames.len()
                            } else {
                                0
                            };
                            let feet = s.opaque_max_y.get(fidx).copied().unwrap_or(s.orig_h);
                            Some((s.frames[fidx].clone(), s.orig_w, s.orig_h, feet))
                        }
                    }) {
                        let draw_x = p.x - ow * 0.5 + ox;
                        let draw_y = vy - oh * 0.5 + oy - p.z;
                        // Fade tall/overhead props to translucent whenever a visible unit sorts BEHIND them (`uy + 1 < item_sort_y`)!
                        let occludes_unit = !show_in
                            && !p.destroyed
                            && (p.cover_height >= 16 || oh >= 40.0 || p.is_overhead)
                            && vis_units.iter().any(|&(ux, uy, uvy)| {
                                uy + 1.0 < item_sort_y
                                    && ux >= draw_x + 4.0
                                    && ux <= draw_x + ow - 4.0
                                    && uvy >= draw_y
                                    && uvy - 22.0 <= draw_y + oh
                            });
                        let alpha = if occludes_unit { 0.46 } else { 1.0 };

                        // Cast shadow ONLY for visible props (avoids extra draws in Fog of War):
                        // the prop's own silhouette projected SE, length scaled by its height.
                        // Large flat walkable structures (bridge decks, piers, platforms, dams) cast none.
                        let prop_vis = world.is_world_visible(p.x, p.y);
                        let is_flat_structure = p.cover_height <= 8 && p.radius >= 60.0;
                        if assets.filter_mode == VisualFilterMode::Hd4xXbr
                            && !p.destroyed
                            && prop_vis
                            && !show_in
                            && !is_flat_structure
                        {
                            let feet = sprite_feet.clamp(1.0, oh);
                            // Elevated props (arches, camo nets) cast their shadow on the ground below,
                            // displaced right by their height above it.
                            let lift = p.z.max(0.0);
                            draw_projected_shadow(
                                &tex,
                                draw_x + lift * 0.5,
                                draw_y + lift,
                                ow,
                                oh,
                                feet,
                                (feet * 0.62).min(70.0),
                                0.50,
                                0.32 * alpha,
                            );
                        }
                        // Always draw props through the active shader with uniform tint so Fog-of-War overlay
                        // darkens them cleanly ONCE without double-darkening or Nearest<->xBR pop-switching!
                        assets.bind_hd_shader_ex(&tex, false, false, if prop_vis { 0.26 } else { 0.08 });
                        draw_texture_ex(
                            &tex,
                            draw_x,
                            draw_y,
                            Color::new(1.0, 1.0, 1.0, alpha),
                            DrawTextureParams {
                                dest_size: Some(vec2(ow, oh)),
                                ..Default::default()
                            },
                        );
                        assets.unbind_shader();
                    }
                }
                if (p.is_objective || p.is_protect_objective) && !p.destroyed {
                    let frac = (p.hp as f32 / p.max_hp.max(1) as f32).clamp(0.0, 1.0);
                    let bw = 58.0;
                    let bar_col = if p.is_protect_objective {
                        Color::new(0.26, 0.78, 1.0, 1.0)
                    } else {
                        Color::new(1.0, 0.78, 0.15, 1.0)
                    };
                    draw_rectangle(p.x - bw * 0.5, vy - 96.0 - p.z, bw, 6.5, Color::new(0.0, 0.0, 0.0, 0.84));
                    draw_rectangle(
                        p.x - bw * 0.5 + 1.0,
                        vy - 95.0 - p.z,
                        (bw - 2.0) * frac,
                        4.5,
                        bar_col,
                    );
                }
            }
            RenderItem::Unit(ui) => {
                draw_unit(world, &world.units[ui], ui, pak, db, assets, cam.zoom);
            }
        }
    }

    // 5) Draw Persistent Smoke Clouds using authentic 15-frame `sprites/Smoke.tc`!
    let smoke_frames: Vec<Texture2D> = assets
        .get_sprite(pak, "sprites/Smoke.tc")
        .map(|s| s.frames.clone())
        .unwrap_or_default();

    for (si, sm) in world.smokes.iter().enumerate() {
        let vy = sm.y * ISO_Y;
        if !smoke_frames.is_empty() {
            for k in 0..3 {
                let phase = now * 4.5 + (si as f32) * 2.1 + (k as f32) * 4.7;
                let fidx = (phase as usize) % smoke_frames.len();
                let ox = (phase * 0.45).sin() * sm.radius * 0.35;
                let oy = (phase * 0.38 + k as f32).cos() * sm.radius * 0.20 - (k as f32) * 5.0;
                let sz = sm.radius * (1.25 + (k as f32) * 0.22);
                let tex = &smoke_frames[fidx];
                assets.bind_hd_shader_ex(tex, false, false, 0.0);
                draw_texture_ex(
                    tex,
                    sm.x + ox - sz * 0.5,
                    vy + oy - sz * 0.5,
                    Color::new(0.86, 0.86, 0.82, 0.46),
                    DrawTextureParams {
                        dest_size: Some(vec2(sz, sz)),
                        ..Default::default()
                    },
                );
                assets.unbind_shader();
            }
        } else {
            draw_ellipse(sm.x, vy, sm.radius, sm.radius * ISO_Y, 0.0, Color::new(0.75, 0.76, 0.74, 0.42));
        }
    }

    // 6) Draw Muzzle Flashes, Staggered Bullet Tracers, Physical Projectiles, Particles & Explosions
    for mf in &world.muzzle_flashes {
        let a = (mf.timer / mf.max_time).clamp(0.0, 1.0);
        let vy = mf.y * ISO_Y - 8.0;
        let len = mf.size * (1.2 + (1.0 - a) * 0.8);
        let px = -mf.dy * mf.size * 0.45;
        let py = mf.dx * mf.size * 0.45 * ISO_Y;
        let tip_x = mf.x + mf.dx * len;
        let tip_y = vy + mf.dy * len * ISO_Y;
        draw_triangle(
            vec2(mf.x + px, vy + py),
            vec2(mf.x - px, vy - py),
            vec2(tip_x, tip_y),
            Color::new(1.0, if mf.is_flame { 0.58 } else { 0.88 }, 0.22, a * 0.92),
        );
        draw_circle(
            mf.x + mf.dx * (len * 0.3),
            vy + mf.dy * (len * 0.3) * ISO_Y,
            mf.size * 0.48 * a,
            Color::new(1.0, 0.98, 0.78, a),
        );
    }

    for tr in &world.tracers {
        if tr.delay > 0.0 {
            continue;
        }
        let p = 1.0 - (tr.timer / tr.max_time).clamp(0.0, 1.0);
        let (vy0, vy1) = (tr.y0 * ISO_Y - 8.0, tr.y1 * ISO_Y - 6.0);
        let tail = (p - 0.36).max(0.0);
        let x_a = tr.x0 + (tr.x1 - tr.x0) * tail;
        let y_a = vy0 + (vy1 - vy0) * tail;
        let x_b = tr.x0 + (tr.x1 - tr.x0) * p;
        let y_b = vy0 + (vy1 - vy0) * p;
        draw_line(x_a, y_a, x_b, y_b, 2.4, Color::new(1.0, 0.75, 0.22, 0.42));
        draw_line(x_a, y_a, x_b, y_b, 1.2, Color::new(1.0, 0.98, 0.78, 0.96));
    }

    // Physical flying projectiles (parabolic grenades/mortars with ground shadow, rockets/tank shells with glowing tail!)
    for proj in &world.projectiles {
        let p = 1.0 - (proj.timer / proj.max_time).clamp(0.0, 1.0);
        let gx = proj.x0 + (proj.x1 - proj.x0) * p;
        let gy = proj.y0 + (proj.y1 - proj.y0) * p;
        let gvy = gy * ISO_Y;
        if proj.is_arc {
            let dist = ((proj.x1 - proj.x0).powi(2) + (proj.y1 - proj.y0).powi(2)).sqrt();
            let arc_h = (dist * 0.26).clamp(32.0, 82.0);
            let z = (p * std::f32::consts::PI).sin() * arc_h;
            // Ground shadow
            draw_ellipse(
                gx,
                gvy,
                3.2,
                2.0,
                0.0,
                Color::new(0.0, 0.0, 0.0, 0.42 * (1.0 - (z / 120.0).min(0.6))),
            );
            // Grenade body + brass rim glint
            draw_circle(gx, gvy - z - 4.0, 3.2, Color::new(0.20, 0.27, 0.14, 1.0));
            draw_circle_lines(gx, gvy - z - 4.0, 3.8, 1.0, Color::new(1.0, 0.86, 0.35, 0.85));
        } else {
            let tail = (p - 0.18).max(0.0);
            let tx0 = proj.x0 + (proj.x1 - proj.x0) * tail;
            let ty0 = (proj.y0 + (proj.y1 - proj.y0) * tail) * ISO_Y - 8.0;
            let ty1 = gvy - 8.0;
            draw_line(tx0, ty0, gx, ty1, 3.4, Color::new(1.0, 0.52, 0.10, 0.85));
            draw_circle(gx, ty1, 3.2, Color::new(1.0, 0.95, 0.65, 1.0));
        }
    }

    // Dynamic Particles (sparks, dirt, blood mist, flamethrower flames, and authentic Smoke.tc puffs)
    for pt in &world.particles {
        let frac = 1.0 - (pt.timer / pt.max_time).clamp(0.0, 1.0);
        let alpha = (1.0 - frac).clamp(0.0, 1.0) * pt.color[3];
        let py = pt.y * ISO_Y - pt.z;
        if pt.use_smoke_sprite && !smoke_frames.is_empty() {
            let fidx = ((frac * (smoke_frames.len() - 1) as f32) as usize).min(smoke_frames.len() - 1);
            let sz = pt.size * (0.7 + frac * 0.9);
            let tex = &smoke_frames[fidx];
            assets.bind_hd_shader_ex(tex, false, false, 0.0);
            draw_texture_ex(
                tex,
                pt.x - sz * 0.5,
                py - sz * 0.5,
                Color::new(pt.color[0], pt.color[1], pt.color[2], alpha),
                DrawTextureParams {
                    dest_size: Some(vec2(sz, sz)),
                    ..Default::default()
                },
            );
            assets.unbind_shader();
        } else {
            let sz = pt.size * (1.0 - frac * 0.45);
            draw_circle(
                pt.x,
                py,
                sz.max(1.0),
                Color::new(pt.color[0], pt.color[1], pt.color[2], alpha),
            );
        }
    }

    // Multi-layered Explosions using authentic `data/effects.txt` animated sprites (`HVExplosion.tc` 11f + `explosiondust.tc` 17f)!
    let hv_exp_frames: Vec<Texture2D> = assets
        .get_sprite(pak, "sprites/HVExplosion.tc")
        .map(|s| s.frames.clone())
        .unwrap_or_default();
    let exp_dust_frames: Vec<Texture2D> = assets
        .get_sprite(pak, "sprites/explosiondust.tc")
        .map(|s| s.frames.clone())
        .unwrap_or_default();

    for ex in &world.explosions {
        let vy = ex.y * ISO_Y;
        let t = 1.0 - (ex.timer / ex.max_time).clamp(0.0, 1.0);
        let r = ex.max_radius * (0.22 + t * 0.82);
        let alpha = (1.0 - t).clamp(0.0, 1.0);

        // Ground scorch flash + expanding shockwave ring
        draw_ellipse_lines(
            ex.x,
            vy,
            r * 1.25,
            r * 1.25 * ISO_Y,
            0.0,
            2.6 * alpha,
            Color::new(1.0, 0.90, 0.72, alpha * 0.65),
        );
        if !exp_dust_frames.is_empty() {
            let didx = ((t * (exp_dust_frames.len() - 1) as f32) as usize).min(exp_dust_frames.len() - 1);
            let dsz = r * 1.95;
            let dtex = &exp_dust_frames[didx];
            assets.bind_hd_shader_ex(dtex, false, false, 0.0);
            draw_texture_ex(
                dtex,
                ex.x - dsz * 0.5,
                vy - dsz * 0.60,
                Color::new(0.95, 0.90, 0.82, alpha * 0.82),
                DrawTextureParams {
                    dest_size: Some(vec2(dsz, dsz)),
                    ..Default::default()
                },
            );
            assets.unbind_shader();
        }
        if !hv_exp_frames.is_empty() && t < 0.82 {
            let et = (t / 0.82).clamp(0.0, 1.0);
            let eidx = ((et * (hv_exp_frames.len() - 1) as f32) as usize).min(hv_exp_frames.len() - 1);
            let esz = r * 1.75;
            let etex = &hv_exp_frames[eidx];
            assets.bind_hd_shader_ex(etex, false, false, 0.0);
            draw_texture_ex(
                etex,
                ex.x - esz * 0.5,
                vy - esz * 0.64,
                Color::new(1.0, 1.0, 1.0, (1.0 - et * 0.35).clamp(0.0, 1.0)),
                DrawTextureParams {
                    dest_size: Some(vec2(esz, esz)),
                    ..Default::default()
                },
            );
            assets.unbind_shader();
        } else if t < 0.65 {
            let fire_a = (1.0 - t / 0.65).clamp(0.0, 1.0);
            draw_circle(ex.x, vy - r * 0.18, r * 0.72, Color::new(1.0, 0.42, 0.06, fire_a * 0.78));
            draw_circle(ex.x, vy - r * 0.22, r * 0.44, Color::new(1.0, 0.92, 0.45, fire_a * 0.95));
        }
    }

    // 6B) Bloom: additive glow around explosions, muzzle flashes and rockets (drawn before the fog of
    //     war so glows in unseen areas stay dimmed).
    if assets.filter_mode == VisualFilterMode::Hd4xXbr {
        draw_bloom(world, cam.x, cam_vy, view_half_w, view_half_h);
    }

    // 7) Silky-Smooth GPU Fog of War (2-pass blurred linear texture in 1 draw call — zero jagged squares!)
    ensure_smooth_world_fow(world, assets);
    if let Some(ftex) = assets.world_fow_tex.as_ref().filter(|_| !dbg_env("PTG_DBG_NO_FOW")) {
        let map_w = (world.fow_w as f32) * world.fow_cell;
        let map_h_iso = (world.fow_h as f32) * world.fow_cell * ISO_Y;
        draw_texture_ex(
            ftex,
            world.level.min_x as f32,
            world.level.min_y as f32 * ISO_Y,
            WHITE,
            DrawTextureParams {
                dest_size: Some(vec2(map_w, map_h_iso)),
                ..Default::default()
            },
        );
    }

    // Dev: `PTG_DBG_NAV=1` overlays the rasterised `.tee` nav grid (red = blocked, blue = trench).
    if dbg_env("PTG_DBG_NAV") {
        let c = world.nav_cell;
        for gy in 0..world.nav_h {
            for gx in 0..world.nav_w {
                let cell = world.nav_grid[gy * world.nav_w + gx];
                let col = if !cell.walkable {
                    Color::new(1.0, 0.1, 0.1, 0.35)
                } else if cell.is_trench {
                    Color::new(0.2, 0.5, 1.0, 0.40)
                } else {
                    continue;
                };
                let x = world.level.min_x as f32 + gx as f32 * c;
                let y = (world.level.min_y as f32 + gy as f32 * c) * ISO_Y;
                draw_rectangle(x, y, c, c * ISO_Y, col);
            }
        }
    }

    // 8) Authentic Tactical Target Lock-On (with Gradient Aim Cone, Blast/Scatter Radius & Up/Down AP Arrows!)
    //    OR Hover Preview (A* Path + Enemy Exposure Lines OR Fire/Watch Preview)
    let mut cursor_pill: Option<(f32, f32, String, Color)> = None;
    struct LockOverlayData {
        screen_pos: Vec2,
        chance: f32,
        cover_label: &'static str,
        spend_ap: i32,
        min_ap: i32,
        max_ap: i32,
        fixed_ap: bool,
        blast_m: f32,
        ok: bool,
        target_name: String,
        /// Set when the weapon already fired its `max fire rate in a turn` (weaponinfo column 3).
        limit_note: Option<String>,
    }
    let mut lock_overlay: Option<LockOverlayData> = None;

    if world.active_faction == world.view_faction() && !world.any_unit_moving() {
        if let Some(tl) = target_lock {
            if let Some(su) = world.units.get(tl.shooter_idx) {
                if su.alive && su.faction == world.active_faction {
                    if let Some(wdef) = su.active_weapon_def(db) {
                        let extra_ap = (tl.spend_ap - wdef.min_ap).max(0);
                        let (chance, cover, ap_cost) = world.calc_hit_chance_with_extra_ap(
                            tl.shooter_idx,
                            tl.target_x,
                            tl.target_y,
                            tl.target_unit,
                            extra_ap,
                            db,
                        );
                        let limit_hit = su.rounds_left_this_turn(db) == 0;
                        let ok = chance > 0.0 && su.ap >= ap_cost && !limit_hit;
                        let grad_col = if ok {
                            accuracy_gradient_color(chance, 0.94)
                        } else {
                            Color::new(0.65, 0.65, 0.68, 0.60)
                        };
                        let grad_fill = if ok {
                            accuracy_gradient_color(chance, 0.14)
                        } else {
                            Color::new(0.5, 0.5, 0.5, 0.06)
                        };

                        // Authentic narrowing colored shooting lines (`id_0130` & `GRADIENT_MULTIPLIER`)!
                        let dx = tl.target_x - su.x;
                        let dy = tl.target_y - su.y;
                        let dist = (dx * dx + dy * dy).sqrt().max(1.0);
                        let spread_half = ((1.0 - chance) * 28.0).clamp(3.0, 26.0);
                        let nx = -dy / dist * spread_half;
                        let ny = dx / dist * spread_half;

                        let p0 = vec2(su.x, su.y * ISO_Y - 8.0);
                        let pt_l = vec2(tl.target_x + nx, (tl.target_y + ny) * ISO_Y - 6.0);
                        let pt_r = vec2(tl.target_x - nx, (tl.target_y - ny) * ISO_Y - 6.0);
                        let pt_c = vec2(tl.target_x, tl.target_y * ISO_Y - 6.0);

                        draw_triangle(p0, pt_l, pt_r, grad_fill);
                        draw_line(p0.x, p0.y, pt_l.x, pt_l.y, 1.9 / cam.zoom.max(1.0), grad_col);
                        draw_line(p0.x, p0.y, pt_r.x, pt_r.y, 1.9 / cam.zoom.max(1.0), grad_col);
                        draw_line(p0.x, p0.y, pt_c.x, pt_c.y, 1.0 / cam.zoom.max(1.0), Color::new(grad_col.r, grad_col.g, grad_col.b, 0.45));

                        // Explosion blast radius + shrinking scatter zone for grenades/bazooka/mortar/tank!
                        let br = wdef.blast_world_radius();
                        if br > 0.0 {
                            let scatter = ((1.0 - chance) * 42.0).max(4.0);
                            draw_ellipse(tl.target_x, tl.target_y * ISO_Y, br, br * ISO_Y, 0.0, Color::new(1.0, 0.36, 0.08, 0.20));
                            draw_ellipse_lines(tl.target_x, tl.target_y * ISO_Y, br, br * ISO_Y, 0.0, 1.8 / cam.zoom.max(1.0), Color::new(1.0, 0.56, 0.14, 0.90));
                            draw_ellipse_lines(tl.target_x, tl.target_y * ISO_Y, scatter, scatter * ISO_Y, 0.0, 1.3 / cam.zoom.max(1.0), grad_col);
                        }

                        // Original lock-on cursor sprite (`kursor_aim_lock.tc` / `kursor_aim_grenade_lock.tc`)
                        let cur_path = if !ok {
                            "sprites/cursors/kursor_aim_error.tc"
                        } else if wdef.is_ballistic() {
                            "sprites/cursors/kursor_aim_grenade_lock.tc"
                        } else {
                            "sprites/cursors/kursor_aim_lock.tc"
                        };
                        draw_world_cursor_sprite(assets, pak, cur_path, tl.target_x, tl.target_y * ISO_Y - 6.0, grad_col, 0.85);

                        let target_name = tl
                            .target_unit
                            .and_then(|ti| world.units.get(ti))
                            .map(|u| format!("{} ({} HP)", u.name, u.hp))
                            .unwrap_or_else(|| loc(db.language, "ground_target").to_string());

                        let fixed_ap = matches!(
                            wdef.category.as_str(),
                            "medikit" | "radio" | "flamethrower"
                        );
                        lock_overlay = Some(LockOverlayData {
                            screen_pos: cam.world_to_screen(tl.target_x, tl.target_y),
                            chance,
                            cover_label: cover.label(),
                            spend_ap: ap_cost,
                            min_ap: wdef.min_ap,
                            max_ap: if fixed_ap { wdef.min_ap } else { su.ap },
                            fixed_ap,
                            blast_m: br,
                            ok,
                            target_name,
                            limit_note: limit_hit.then(|| format!("FIRE LIMIT: {}x PER TURN - SWITCH WEAPON", wdef.max_fire_rate.max(1))),
                        });
                    }
                }
            }
        } else if !mouse_in_hud {
            if let Some(sel_i) = world.selected_unit {
                if world.units[sel_i].alive && world.units[sel_i].faction == world.active_faction {
                    let su = &world.units[sel_i];
                    let firing = action_mode == ActionMode::Fire
                        || hover_unit
                            .map(|hi| world.units[hi].faction != su.faction && world.units[hi].alive)
                            .unwrap_or(false);

                    if action_mode == ActionMode::Watch {
                        draw_world_cursor_sprite(assets, pak, "sprites/cursors/kursor_lookat.tc", hover_world.x, hover_world.y * ISO_Y, WHITE, 0.75);
                        let sp = cam.world_to_screen(hover_world.x, hover_world.y);
                        let ok = su.ap >= 1;
                        let txt = if ok {
                            loc(db.language, "set_watch").to_string()
                        } else {
                            loc(db.language, "need_1ap").to_string()
                        };
                        cursor_pill = Some((
                            sp.x,
                            sp.y - 30.0,
                            txt,
                            if ok {
                                Color::new(0.10, 0.32, 0.42, 0.94)
                            } else {
                                Color::new(0.45, 0.14, 0.12, 0.92)
                            },
                        ));
                    } else if firing {
                        let (tx, ty) = if let Some(hi) = hover_unit {
                            (world.units[hi].x, world.units[hi].y)
                        } else {
                            (hover_world.x, hover_world.y)
                        };
                        let (chance, cover, ap_cost) = world.calc_hit_chance_with_extra_ap(
                            sel_i,
                            tx,
                            ty,
                            hover_unit,
                            su.aim_extra_ap,
                            db,
                        );
                        let limit_hit = su.rounds_left_this_turn(db) == 0;
                        let ok = chance > 0.0 && su.ap >= ap_cost && !limit_hit;
                        let col = if ok {
                            accuracy_gradient_color(chance, 0.92)
                        } else {
                            Color::new(0.65, 0.65, 0.68, 0.55)
                        };
                        draw_line(su.x, su.y * ISO_Y - 8.0, tx, ty * ISO_Y - 6.0, 2.0 / cam.zoom.max(1.0), col);
                        if let Some(wdef) = su.active_weapon_def(db) {
                            let br = wdef.blast_world_radius();
                            if br > 0.0 {
                                draw_ellipse(tx, ty * ISO_Y, br, br * ISO_Y, 0.0, Color::new(1.0, 0.35, 0.1, 0.18));
                                draw_ellipse_lines(tx, ty * ISO_Y, br, br * ISO_Y, 0.0, 1.5 / cam.zoom.max(1.0), Color::new(1.0, 0.56, 0.15, 0.88));
                            }
                            let cur_p = if !ok {
                                "sprites/cursors/kursor_aim_error.tc"
                            } else if wdef.category == "medikit" {
                                "sprites/cursors/kursor_heal.tc"
                            } else if wdef.category == "radio" {
                                "sprites/cursors/kursor_airstrike.tc"
                            } else if wdef.is_ballistic() {
                                "sprites/cursors/kursor_aim_grenade.tc"
                            } else {
                                "sprites/cursors/kursor_aim.tc"
                            };
                            draw_world_cursor_sprite(assets, pak, cur_p, tx, ty * ISO_Y - 6.0, col, 0.80);
                        }
                        let sp = cam.world_to_screen(tx, ty);
                        let txt = if ok {
                            format!(
                                "{}% HIT | {} | {}+ AP  {}",
                                (chance * 100.0).round() as i32,
                                cover.label(),
                                ap_cost,
                                loc(db.language, "click_lock")
                            )
                        } else if limit_hit {
                            let n = su.active_weapon_def(db).map(|w| w.max_fire_rate.max(1)).unwrap_or(1);
                            format!("FIRE LIMIT: {}x PER TURN - SWITCH WEAPON [1-5]", n)
                        } else if su.ap < ap_cost {
                            format!("{} AP ({}/{})", ap_cost, su.ap, ap_cost)
                        } else {
                            loc(db.language, "blocked_oor").to_string()
                        };
                        cursor_pill = Some((
                            sp.x,
                            sp.y - 36.0,
                            txt,
                            if ok { Color::new(0.14, 0.22, 0.14, 0.94) } else { Color::new(0.32, 0.14, 0.14, 0.92) },
                        ));
                    } else {
                        // Fast O(1) distance check + nav-cell A* cache so panning into Fog of War NEVER runs 2,200-node A* at 60Hz!
                        let upa = if su.is_vehicle {
                            34.0
                        } else {
                            su.stance.units_per_ap()
                        };
                        let direct_d = ((hover_world.x - su.x).powi(2) + (hover_world.y - su.y).powi(2)).sqrt();
                        let max_reach = (su.ap as f32) * upa + 12.0;
                        // Always route with A* over the `.tee` nav grid (cached per grid cell), even beyond the
                        // unit's AP reach, so the preview bends around rocks, houses and cliffs like the original.
                        let _ = (direct_d, max_reach);
                        let (ok, cost, pts) = {
                            let (su_gx, su_gy) = world
                                .world_to_nav(su.x, su.y)
                                .map(|(x, y)| (x as i32, y as i32))
                                .unwrap_or((-1, -1));
                            let (gx, gy) = world
                                .world_to_nav(hover_world.x, hover_world.y)
                                .map(|(x, y)| (x as i32, y as i32))
                                .unwrap_or((-1, -1));
                            let cache_key = (
                                sel_i,
                                su_gx,
                                su_gy,
                                gx,
                                gy,
                                su.ap,
                                su.stance as u8,
                                world.nav_version,
                            );
                            let cached = match assets.hover_path_cache {
                                Some((k, ref res)) if k == cache_key => res.clone(),
                                _ => {
                                    let computed = world
                                        .compute_path(sel_i, hover_world.x, hover_world.y)
                                        .map(|(p, _d, ap)| (p, ap));
                                    assets.hover_path_cache = Some((cache_key, computed.clone()));
                                    computed
                                }
                            };
                            match cached {
                                Some((pts, ap)) => (ap <= su.ap, ap, pts),
                                None => (false, 999, Vec::new()),
                            }
                        };
                        let col = if ok {
                            Color::new(0.95, 0.88, 0.32, 0.92)
                        } else {
                            Color::new(0.9, 0.25, 0.2, 0.78)
                        };
                        if !pts.is_empty() {
                            draw_move_path(world, su, &pts, upa, cam.zoom);
                        }

                        // Authentic `id_0147` movement threat lines: warn if destination is exposed to enemy fire / Overwatch!
                        let mut in_enemy_overwatch = false;
                        let mut exposed_enemies = 0usize;
                        if ok {
                            for eu in &world.units {
                                if !eu.alive || eu.mounted_in.is_some() || eu.faction == su.faction || !eu.spotted {
                                    continue;
                                }
                                let d = ((eu.x - hover_world.x).powi(2) + (eu.y - hover_world.y).powi(2)).sqrt();
                                if d <= 410.0 && world.has_los(eu.x, eu.y, hover_world.x, hover_world.y) {
                                    let ow_hit = eu.can_overwatch(db) && eu.is_in_overwatch_cone(hover_world.x, hover_world.y);
                                    if ow_hit {
                                        in_enemy_overwatch = true;
                                    }
                                    exposed_enemies += 1;
                                    let lcol = if ow_hit {
                                        Color::new(1.0, 0.18, 0.14, 0.78)
                                    } else {
                                        Color::new(1.0, 0.52, 0.18, 0.36)
                                    };
                                    draw_line(
                                        eu.x,
                                        eu.y * ISO_Y - 8.0,
                                        hover_world.x,
                                        hover_world.y * ISO_Y - 4.0,
                                        if ow_hit { 1.9 / cam.zoom.max(1.0) } else { 1.1 / cam.zoom.max(1.0) },
                                        lcol,
                                    );
                                }
                            }
                        }

                        // Authentic original movement/mount cursor sprite (`kursor_run/walk/crawl/drive/mount.tc`)!
                        let hover_empty_veh = hover_unit
                            .and_then(|hi| world.units.get(hi))
                            .map(|v| v.is_vehicle && v.passengers.is_empty() && !su.is_vehicle)
                            .unwrap_or(false);
                        let move_cur = if hover_empty_veh {
                            "sprites/cursors/kursor_mount.tc"
                        } else if su.is_vehicle {
                            "sprites/cursors/kursor_drive.tc"
                        } else {
                            match su.stance {
                                Stance::Stand => "sprites/cursors/kursor_run.tc",
                                Stance::Crouch => "sprites/cursors/kursor_walk.tc",
                                Stance::Prone => "sprites/cursors/kursor_crawl.tc",
                            }
                        };
                        let dest_dip = if su.is_vehicle { 0.0 } else { ground_dip(world, hover_world.x, hover_world.y) };
                        if !draw_world_cursor_sprite(
                            assets,
                            pak,
                            move_cur,
                            hover_world.x,
                            hover_world.y * ISO_Y + dest_dip,
                            col,
                            0.72,
                        ) {
                            draw_ellipse_lines(
                                hover_world.x,
                                hover_world.y * ISO_Y,
                                10.0,
                                10.0 * ISO_Y,
                                0.0,
                                1.6 / cam.zoom.max(1.0),
                                col,
                            );
                        }

                        let dest_cover = world
                            .units
                            .iter()
                            .filter(|e| e.alive && e.faction != su.faction && e.spotted)
                            .map(|e| world.cover_at(hover_world.x, hover_world.y, e.x, e.y))
                            .max_by_key(|c| (c.hit_penalty() * 100.0) as i32)
                            .unwrap_or_else(|| {
                                if world.is_in_trench(hover_world.x, hover_world.y) {
                                    CoverLevel::Half
                                } else {
                                    CoverLevel::None
                                }
                            });

                        let sp = cam.world_to_screen(hover_world.x, hover_world.y);
                        let txt = if ok {
                            let rem = su.ap - cost;
                            let ow = if rem >= 3 { " [OVERWATCH]" } else { "" };
                            let cv = if dest_cover != CoverLevel::None {
                                format!(" | {}", dest_cover.label())
                            } else {
                                String::new()
                            };
                            let warn = if in_enemy_overwatch {
                                format!(" | {}", loc(db.language, "enemy_ow"))
                            } else if exposed_enemies > 0 && dest_cover == CoverLevel::None {
                                format!(" | {}", loc(db.language, "exposed"))
                            } else {
                                String::new()
                            };
                            format!("-{} AP ({} AP){}{}{}", cost, rem, ow, cv, warn)
                        } else if pts.is_empty() {
                            loc(db.language, "impassable").into()
                        } else {
                            format!("{} AP ({}/{})", cost, su.ap, cost)
                        };
                        cursor_pill = Some((
                            sp.x,
                            sp.y - 30.0,
                            txt,
                            if !ok {
                                Color::new(0.55, 0.14, 0.12, 0.92)
                            } else if in_enemy_overwatch {
                                Color::new(0.68, 0.16, 0.12, 0.94)
                            } else {
                                Color::new(0.18, 0.26, 0.14, 0.92)
                            },
                        ));
                    }
                }
            }
        }
    }

    // 9) Single transition to screen space for Atmosphere/Weather + Lock-On Arrows/Controls + cursor pill + floating combat texts!
    set_default_camera();
    gl_use_default_material();

    if assets.filter_mode == VisualFilterMode::Hd4xXbr {
        draw_atmosphere_and_vignette(weather, now, sw, sh);
    }

    let mut lock_action = LockUiAction::None;
    if let Some(lo) = lock_overlay {
        let (mx, my) = mouse_position();
        let clicked = !mouse_in_hud && is_mouse_button_pressed(MouseButton::Left);
        let up_tex = assets.get_ui_hd(pak, "sprites/cursors/kursor_aim_lock_up.tc");
        let dn_tex = assets.get_ui_hd(pak, "sprites/cursors/kursor_aim_lock_down.tc");
        let fnt = assets.font_bold.as_ref().or(assets.font_regular.as_ref());

        // Authentic Up/Down AP adjustment arrows (`kursor_aim_lock_up.tc` & `kursor_aim_lock_down.tc`) directly above/below target!
        // Keep arrows strictly outside the Top-Right Minimap (`x > sw - 224 && y < 294`)!
        let mut cx = lo.screen_pos.x.clamp(80.0, sw - 80.0);
        let cy = lo.screen_pos.y.clamp(116.0, sh - 250.0);
        if cx > sw - 242.0 && cy - 62.0 < 296.0 {
            cx = (sw - 246.0).max(80.0);
        }

        let arrow_sz = 34.0;
        let up_rect = Rect::new(cx - arrow_sz * 0.5, cy - 62.0, arrow_sz, arrow_sz);
        let dn_rect = Rect::new(cx - arrow_sz * 0.5, cy + 28.0, arrow_sz, arrow_sz);
        let can_up = !lo.fixed_ap && lo.spend_ap < lo.max_ap;
        let can_dn = !lo.fixed_ap && lo.spend_ap > lo.min_ap;

        // Draw UP (+1 AP) Arrow Button
        let up_hov = !mouse_in_hud && up_rect.contains(vec2(mx, my));
        crate::ui::skin::concrete_plate(
            crate::ui::skin::Shape::Rect,
            up_rect.x,
            up_rect.y,
            up_rect.w,
            up_rect.h,
            if can_up && up_hov { Color::new(0.62, 0.86, 0.50, 1.0) } else if can_up { Color::new(0.66, 0.63, 0.55, 1.0) } else { Color::new(0.40, 0.39, 0.36, 0.75) },
            true,
        );
        if let Some(ref tex) = up_tex {
            draw_texture_ex(
                tex,
                up_rect.x + 3.0,
                up_rect.y + 3.0,
                if can_up { WHITE } else { Color::new(0.5, 0.5, 0.5, 0.5) },
                DrawTextureParams {
                    dest_size: Some(vec2(up_rect.w - 6.0, up_rect.h - 6.0)),
                    ..Default::default()
                },
            );
        } else {
            draw_text_ex("+AP", up_rect.x + 4.0, up_rect.y + 22.0, TextParams { font: fnt, font_size: 16, font_scale: 0.75, color: WHITE, ..Default::default() });
        }
        if can_up && up_hov && clicked {
            lock_action = LockUiAction::IncreaseAp;
        }

        // Draw DOWN (-1 AP) Arrow Button
        let dn_hov = !mouse_in_hud && dn_rect.contains(vec2(mx, my));
        crate::ui::skin::concrete_plate(
            crate::ui::skin::Shape::Rect,
            dn_rect.x,
            dn_rect.y,
            dn_rect.w,
            dn_rect.h,
            if can_dn && dn_hov { Color::new(0.95, 0.66, 0.40, 1.0) } else if can_dn { Color::new(0.66, 0.63, 0.55, 1.0) } else { Color::new(0.40, 0.39, 0.36, 0.75) },
            true,
        );
        if let Some(ref tex) = dn_tex {
            draw_texture_ex(
                tex,
                dn_rect.x + 3.0,
                dn_rect.y + 3.0,
                if can_dn { WHITE } else { Color::new(0.5, 0.5, 0.5, 0.5) },
                DrawTextureParams {
                    dest_size: Some(vec2(dn_rect.w - 6.0, dn_rect.h - 6.0)),
                    ..Default::default()
                },
            );
        } else {
            draw_text_ex("-AP", dn_rect.x + 5.0, dn_rect.y + 22.0, TextParams { font: fnt, font_size: 16, font_scale: 0.75, color: WHITE, ..Default::default() });
        }
        if can_dn && dn_hov && clicked {
            lock_action = LockUiAction::DecreaseAp;
        }

        // Side Tactical Lock Card (Accuracy Bar + AP Selector + Fire/Cancel)
        // Automatically flips LEFT of the target when right-side placement would overlap the Top-Right Minimap!
        let card_w = 262.0;
        let card_h = 124.0;
        let card_y = (cy - card_h * 0.5).clamp(56.0, screen_height() - 180.0 - card_h);
        let right_x = cx + 34.0;
        let hits_minimap = right_x + card_w > sw - 222.0 && card_y < 294.0;
        let card_x = if hits_minimap || right_x + card_w > sw - 12.0 {
            (cx - 34.0 - card_w).clamp(12.0, (sw - 224.0 - card_w).max(12.0))
        } else {
            right_x.clamp(12.0, sw - card_w - 12.0)
        };
        let acc_col = if lo.ok { accuracy_gradient_color(lo.chance, 1.0) } else { Color::new(0.85, 0.3, 0.25, 1.0) };

        // Concrete dossier card with a recessed glass face and an accuracy-coloured spine.
        crate::ui::skin::concrete_plate(crate::ui::skin::Shape::Tab, card_x, card_y, card_w, card_h, Color::new(0.64, 0.61, 0.53, 1.0), true);
        crate::ui::skin::inset_well(card_x + 6.0, card_y + 12.0, card_w - 12.0, card_h - 18.0, Color::new(0.06, 0.07, 0.05, 0.94));
        crate::ui::skin::vgrad(card_x + 7.0, card_y + 13.0, 4.0, card_h - 20.0, acc_col, Color::new(acc_col.r * 0.4, acc_col.g * 0.4, acc_col.b * 0.4, 1.0));

        let draw_fit_line = |txt: &str, x: f32, y: f32, max_w: f32, base_scale: f32, col: Color, shadow: bool| {
            let mut sc = base_scale;
            while sc > 0.56 && measure_text(txt, fnt, 16, sc).width > max_w {
                sc -= 0.04;
            }
            if shadow {
                draw_text_ex(
                    txt,
                    (x + 1.0).round(),
                    (y + 1.0).round(),
                    TextParams { font: fnt, font_size: 16, font_scale: sc, color: Color::new(0.0, 0.0, 0.0, 0.85), ..Default::default() },
                );
            }
            draw_text_ex(
                txt,
                x.round(),
                y.round(),
                TextParams { font: fnt, font_size: 16, font_scale: sc, color: col, ..Default::default() },
            );
        };

        // Big hit percentage on the right, target name + cover on the left.
        let pct_txt = if lo.ok { format!("{}%", (lo.chance * 100.0).round() as i32) } else { "--".to_string() };
        let pct_dim = measure_text(&pct_txt, fnt, 16, 1.55);
        let pct_x = card_x + card_w - 14.0 - pct_dim.width;
        draw_text_ex(&pct_txt, pct_x + 1.5, card_y + 44.5, TextParams { font: fnt, font_size: 16, font_scale: 1.55, color: Color::new(0.0, 0.0, 0.0, 0.85), ..Default::default() });
        draw_text_ex(&pct_txt, pct_x, card_y + 43.0, TextParams { font: fnt, font_size: 16, font_scale: 1.55, color: acc_col, ..Default::default() });
        let left_w = (pct_x - card_x - 26.0).max(60.0);
        draw_fit_line(&lo.target_name, card_x + 17.0, card_y + 29.0, left_w, 0.86, WHITE, true);
        let sub_lbl = if lo.ok {
            lo.cover_label.to_string()
        } else if let Some(ref n) = lo.limit_note {
            n.clone()
        } else {
            loc(db.language, "blocked_oor").to_string()
        };
        let sub_col = if lo.ok { Color::new(0.80, 0.78, 0.66, 1.0) } else { Color::new(1.0, 0.56, 0.48, 1.0) };
        draw_fit_line(&sub_lbl, card_x + 17.0, card_y + 45.0, left_w, 0.70, sub_col, true);

        // Accuracy gauge with quarter ticks.
        let bar_x = card_x + 17.0;
        let bar_y = card_y + 52.0;
        let bar_w = card_w - 31.0;
        crate::ui::skin::gauge(bar_x, bar_y, bar_w, 7.0, if lo.ok { lo.chance } else { 0.0 }, acc_col, 4);

        // AP cost line + remaining AP
        let rem_ap = (lo.max_ap - lo.spend_ap).max(0);
        let ap_line = if lo.blast_m > 0.0 {
            format!("AP: {} / {} ({} left) | Blast {}px", lo.spend_ap, lo.max_ap, rem_ap, lo.blast_m.round() as i32)
        } else {
            format!("AP: {} / {} ({} left)  [Up/Dn/Wheel]", lo.spend_ap, lo.max_ap, rem_ap)
        };
        draw_fit_line(&ap_line, card_x + 17.0, card_y + 74.0, card_w - 31.0, 0.70, Color::new(0.95, 0.86, 0.45, 1.0), true);

        // FIRE and CANCEL buttons (soft-key plates like the original L/R soft keys)
        let fire_rect = Rect::new(card_x + 14.0, card_y + 82.0, 146.0, 30.0);
        let canc_rect = Rect::new(card_x + 160.0, card_y + 82.0, card_w - 174.0, 30.0);
        let fire_hov = !mouse_in_hud && fire_rect.contains(vec2(mx, my));
        let canc_hov = !mouse_in_hud && canc_rect.contains(vec2(mx, my));

        crate::ui::skin::concrete_plate(
            crate::ui::skin::Shape::SoftLeft,
            fire_rect.x,
            fire_rect.y,
            fire_rect.w,
            fire_rect.h,
            if !lo.ok {
                Color::new(0.42, 0.41, 0.38, 0.85)
            } else if fire_hov {
                Color::new(1.0, 0.42, 0.30, 1.0)
            } else {
                Color::new(0.82, 0.30, 0.22, 1.0)
            },
            false,
        );
        let fire_lbl = loc(db.language, "fire_confirm");
        let mut fsc = 0.78;
        while fsc > 0.56 && measure_text(fire_lbl, fnt, 16, fsc).width > fire_rect.w - 10.0 {
            fsc -= 0.04;
        }
        let fdim = measure_text(fire_lbl, fnt, 16, fsc);
        draw_text_ex(
            fire_lbl,
            (fire_rect.x + (fire_rect.w - fdim.width) * 0.5).round(),
            (fire_rect.y + 20.0).round(),
            TextParams { font: fnt, font_size: 16, font_scale: fsc, color: if lo.ok { WHITE } else { Color::new(0.6, 0.6, 0.6, 0.8) }, ..Default::default() },
        );

        crate::ui::skin::concrete_plate(
            crate::ui::skin::Shape::SoftRight,
            canc_rect.x,
            canc_rect.y,
            canc_rect.w,
            canc_rect.h,
            if canc_hov { Color::new(0.80, 0.76, 0.64, 1.0) } else { Color::new(0.56, 0.54, 0.46, 1.0) },
            false,
        );
        let canc_lbl = loc(db.language, "cancel");
        let mut csc = 0.76;
        while csc > 0.54 && measure_text(canc_lbl, fnt, 16, csc).width > canc_rect.w - 8.0 {
            csc -= 0.04;
        }
        let cdim = measure_text(canc_lbl, fnt, 16, csc);
        draw_text_ex(
            canc_lbl,
            (canc_rect.x + (canc_rect.w - cdim.width) * 0.5).round(),
            (canc_rect.y + 20.0).round(),
            TextParams { font: fnt, font_size: 16, font_scale: csc, color: WHITE, ..Default::default() },
        );

        if clicked {
            if lo.ok && fire_hov {
                lock_action = LockUiAction::ConfirmFire;
            } else if canc_hov {
                lock_action = LockUiAction::Cancel;
            } else if lock_action == LockUiAction::None && !up_hov && !dn_hov {
                // Clicking directly on the locked target reticule (within 32px) confirms fire (authentic 2nd press of key 5!)
                let d_ret = ((mx - lo.screen_pos.x).powi(2) + (my - lo.screen_pos.y).powi(2)).sqrt();
                if lo.ok && d_ret <= 34.0 {
                    lock_action = LockUiAction::ConfirmFire;
                }
            }
        }
    }

    // Dev: `PTG_DBG_NO_HOVER=1` hides the hover tooltip (clean recordings).
    if let Some((px, py, txt, bg)) = cursor_pill.filter(|_| !dbg_env("PTG_DBG_NO_HOVER")) {
        draw_cursor_pill(assets, px, py, &txt, bg);
    }
    let fnt = assets.font_bold.as_ref().or(assets.font_regular.as_ref());
    for ft in &world.floating_texts {
        let sp = cam.world_to_screen(ft.x, ft.y);
        let c = Color::new(ft.color[0], ft.color[1], ft.color[2], (ft.timer * 1.4).clamp(0.0, 1.0));
        let scale = 18.0 / 16.0;
        let dims = measure_text(&ft.text, fnt, 16, scale);
        let tx = (sp.x - dims.width * 0.5).round();
        let ty = sp.y.round();
        draw_text_ex(&ft.text, tx + 1.5, ty + 1.5, TextParams { font: fnt, font_size: 16, font_scale: scale, color: Color::new(0.0, 0.0, 0.0, c.a * 0.88), ..Default::default() });
        draw_text_ex(&ft.text, tx, ty, TextParams { font: fnt, font_size: 16, font_scale: scale, color: c, ..Default::default() });
    }

    lock_action
}

/// Visual drop of the ground inside trenches/pits at a world point (same depth used to sink soldiers).
fn ground_dip(world: &BattleWorld, x: f32, y: f32) -> f32 {
    let depth = world.level.heightmap.as_ref().map(|hm| hm.trench_depth_world(x, y)).unwrap_or(0.0);
    if depth >= 3.2 {
        (depth * 0.92).clamp(5.0, 9.5)
    } else if world.is_in_trench(x, y) {
        7.0
    } else {
        0.0
    }
}

/// Movement preview: the A* route sampled every few units so it dips down into trenches and climbs
/// back out over the parapet, yellow while the soldier's AP cover it and red beyond, with a marker
/// where the AP run out and small pegs at each turn of the route.
fn draw_move_path(world: &BattleWorld, su: &Unit, pts: &[(f32, f32)], upa: f32, zoom: f32) {
    let k = 1.0 / zoom.max(1.0);
    let reach = su.ap.max(0) as f32 * upa;
    let ok_col = Color::new(0.98, 0.88, 0.30, 0.95);
    let bad_col = Color::new(0.95, 0.26, 0.20, 0.90);
    let shadow = Color::new(0.0, 0.0, 0.0, 0.55);
    // Samples every ~4 world units: (x, flat screen y, dip, distance so far).
    let mut samples: Vec<(f32, f32, f32, f32)> = vec![(su.x, su.y * ISO_Y, ground_dip(world, su.x, su.y), 0.0)];
    let mut prev = (su.x, su.y);
    let mut dist = 0.0f32;
    for &pt in pts {
        let seg = ((pt.0 - prev.0).powi(2) + (pt.1 - prev.1).powi(2)).sqrt();
        let n = (seg / 4.0).ceil().max(1.0) as usize;
        for i in 1..=n {
            let t = i as f32 / n as f32;
            let (x, y) = (prev.0 + (pt.0 - prev.0) * t, prev.1 + (pt.1 - prev.1) * t);
            samples.push((x, y * ISO_Y, ground_dip(world, x, y), dist + seg * t));
        }
        dist += seg;
        prev = pt;
    }
    // Smooth only the dip (box filter, ±4 samples) so the line slopes over the parapet.
    let raw: Vec<f32> = samples.iter().map(|s| s.2).collect();
    let n = raw.len();
    for (i, smp) in samples.iter_mut().enumerate() {
        let (lo, hi) = (i.saturating_sub(4), (i + 4).min(n - 1));
        smp.2 = raw[lo..=hi].iter().sum::<f32>() / (hi - lo + 1) as f32;
    }
    let y_of = |s: &(f32, f32, f32, f32)| s.1 + s.2;
    for pass in 0..2 {
        for w in samples.windows(2) {
            let (a, b) = (&w[0], &w[1]);
            if pass == 0 {
                draw_line(a.0, y_of(a) + 0.8 * k, b.0, y_of(b) + 0.8 * k, 4.2 * k, shadow);
            } else {
                let col = if b.3 <= reach { ok_col } else { bad_col };
                draw_line(a.0, y_of(a), b.0, y_of(b), 2.2 * k, col);
            }
        }
    }
    // Waypoint pegs at each turn of the route.
    let mut acc = 0.0f32;
    let mut pp = (su.x, su.y);
    for &pt in pts.iter().take(pts.len().saturating_sub(1)) {
        acc += ((pt.0 - pp.0).powi(2) + (pt.1 - pp.1).powi(2)).sqrt();
        pp = pt;
        if let Some(sm) = samples.iter().min_by(|a, b| (a.3 - acc).abs().total_cmp(&(b.3 - acc).abs())) {
            draw_circle(sm.0, y_of(sm), 2.6 * k, shadow);
            draw_circle(sm.0, y_of(sm), 1.8 * k, if acc <= reach { ok_col } else { bad_col });
        }
    }
    // Marker where the AP run out.
    if dist > reach && reach > 0.0 {
        if let Some(w) = samples.windows(2).find(|w| w[0].3 <= reach && w[1].3 > reach) {
            let (mx, my) = (w[0].0, y_of(&w[0]));
            draw_poly(mx, my, 4, 5.0 * k, 45.0, shadow);
            draw_poly(mx, my, 4, 3.8 * k, 45.0, bad_col);
        }
    }
}

fn draw_unit(
    world: &BattleWorld,
    u: &Unit,
    ui: usize,
    pak: &PakArchive,
    db: &GameDatabase,
    assets: &mut RenderAssets,
    zoom: f32,
) {
    let vy = u.y * ISO_Y;

    // Authentic trench/dugout depth: soldiers inside a carved trench pit sink waist-deep
    // with their REAL lower legs/boots clipped beneath the parapet rim (and corpses remain inside the pit!).
    let pit_depth = if !u.is_vehicle {
        world
            .level
            .heightmap
            .as_ref()
            .map(|hm| hm.trench_depth_world(u.x, u.y))
            .unwrap_or(0.0)
    } else {
        0.0
    };
    let in_trench_pit = !u.is_vehicle && (world.is_in_trench(u.x, u.y) || pit_depth >= 3.2);
    // The trench art is pre-rendered: its floor is already painted where the soldier stands, so the
    // soldier stays whole and is NOT lowered. Only the part hidden behind the near (camera-side)
    // parapet is clipped, and only when he stands close to it: the closer to that rim, the more of
    // his boots/shins disappear behind it (`trench_sink` = clipped pixels at the bottom).
    let trench_sink = if in_trench_pit {
        let depth_vis = if pit_depth >= 3.2 { (pit_depth * 0.92).clamp(5.0, 9.5) } else { 7.0 };
        let on_floor = |wx: f32, wy: f32| {
            world.is_in_trench(wx, wy)
                || world.level.heightmap.as_ref().map(|hm| hm.trench_depth_world(wx, wy) >= 3.2).unwrap_or(false)
        };
        // Visual distance from the feet to the near rim, sampled at the feet and ±4 to either side.
        let mut gap = 99.0f32;
        for side in [-4.0f32, 0.0, 4.0] {
            let mut d = 1.0f32;
            while d <= 14.0 {
                if !on_floor(u.x + side, u.y + d / ISO_Y) {
                    gap = gap.min(d);
                    break;
                }
                d += 1.0;
            }
        }
        let hidden = (depth_vis * 0.85 - gap * 0.9).max(0.0);
        if u.alive { hidden } else { hidden * 0.6 }
    } else {
        0.0
    };

    if u.alive {
        // Two-layer grounded contact shadow + directional sun shadow (or soft pit-interior AO in trenches!)
        if in_trench_pit {
            draw_ellipse(
                u.x,
                vy + 2.0,
                9.0,
                5.0,
                0.0,
                Color::new(0.0, 0.0, 0.0, 0.44),
            );
        } else if u.is_vehicle {
            // Vehicles: the hull silhouette is cast below (see the sprite pass); here only a soft
            // contact shadow under the hull so it sits on the ground.
            draw_ellipse(u.x, vy + 1.5, 19.0, 9.5, 0.0, Color::new(0.0, 0.0, 0.0, 0.26));
        } else {
            // Soldiers: the body silhouette is cast SE in the sprite pass; this is just the dark
            // contact patch under the boots that grounds them.
            draw_ellipse(u.x + 1.0, vy + 1.5, 7.0, 3.6, 0.0, Color::new(0.0, 0.0, 0.0, 0.34));
        }
    }

    // Hull / Soldier sprite at exact EOB anchor `(x - ow/2 + ox, vy - oh/2 + oy)`
    // Anchor trench foot-clipping to the resting idle pose's bottom row so southern muzzle flashes never pop boots out!
    let idle_feet_y: Option<f32> = if trench_sink > 0.5 && !u.is_vehicle && u.alive {
        let d = (u.facing % 8) + 1;
        let idle_anim = match u.stance {
            Stance::Stand => format!("stand{}", d),
            Stance::Crouch => format!("crouch{}", d),
            Stance::Prone => format!("lie{}", d),
        };
        assets
            .get_eob(pak, &u.eob_path)
            .and_then(|e| e.resolve_anim(&idle_anim))
            .and_then(|(itcp, _, _)| {
                assets
                    .get_sprite(pak, &itcp)
                    .and_then(|s| s.opaque_max_y.first().copied())
            })
    } else {
        None
    };
    let (anim, play_reverse) = u.current_anim_spec(db);
    let resolved = assets
        .get_eob(pak, &u.eob_path)
        .and_then(|e| e.resolve_anim(&anim));
    if let Some((tcp, ox, oy)) = resolved {
        if let Some((tex, ow, oh, frame_feet_y)) = assets.get_sprite(pak, &tcp).and_then(|spr| {
            if spr.frames.is_empty() {
                None
            } else {
                let fidx = u.resolve_frame_index(spr.frames.len(), play_reverse);
                let fy = spr.opaque_max_y.get(fidx).copied().unwrap_or(spr.orig_h);
                Some((spr.frames[fidx].clone(), spr.orig_w, spr.orig_h, fy))
            }
        }) {
            let feet_y = idle_feet_y.map(|iy| iy.min(frame_feet_y)).unwrap_or(frame_feet_y);
            if trench_sink > 0.5 && feet_y > trench_sink + 8.0 {
                // Sink soldier down into the trench & clip ACTUAL boots/legs beneath the parapet rim,
                // passing `UvMaxY` into the xBR shader so neighbor `H` NEVER bleeds hidden boots across the cut!
                let vis_h = (feet_y - trench_sink).clamp(8.0, oh);
                let uv_max_y = (vis_h / oh.max(1.0)).clamp(0.05, 1.0);
                let src_h = uv_max_y * tex.height();
                assets.bind_hd_shader_full(&tex, false, false, false, 0.22, uv_max_y);
                let pit_tint = { let c = uniform_variation(ui); Color::new(c.r * 0.86, c.g * 0.86, c.b * 0.84, 1.0) };
                draw_texture_ex(
                    &tex,
                    u.x - ow * 0.5 + ox,
                    vy - oh * 0.5 + oy,
                    if u.alive { pit_tint } else { WHITE },
                    DrawTextureParams {
                        dest_size: Some(vec2(ow, vis_h)),
                        source: Some(Rect::new(0.0, 0.0, tex.width(), src_h)),
                        ..Default::default()
                    },
                );
            } else {
                let (sx, sy) = (u.x - ow * 0.5 + ox, vy - oh * 0.5 + oy);
                if !u.is_vehicle && u.alive && !in_trench_pit {
                    // Body silhouette cast SE, matching the props' sun direction.
                    draw_projected_shadow(
                        &tex,
                        sx,
                        sy,
                        ow,
                        oh,
                        frame_feet_y,
                        (frame_feet_y * 0.55).min(22.0),
                        0.45,
                        0.30,
                    );
                }
                if !u.is_vehicle && u.alive {
                    draw_soldier_outline(world, u, ui, &tex, sx, sy, ow, oh, zoom);
                }
                if u.is_vehicle {
                    // Hull silhouette cast SE (vehicles are low, so the shadow is short). Wrecks keep theirs.
                    draw_projected_shadow(
                        &tex,
                        u.x - ow * 0.5 + ox,
                        vy - oh * 0.5 + oy,
                        ow,
                        oh,
                        frame_feet_y,
                        (frame_feet_y * 0.30).min(16.0),
                        0.45,
                        0.34,
                    );
                }
                assets.bind_hd_shader_ex(&tex, false, false, 0.22);
                draw_texture_ex(
                    &tex,
                    u.x - ow * 0.5 + ox,
                    vy - oh * 0.5 + oy,
                    if u.is_vehicle {
                        WHITE
                    } else if in_trench_pit && u.alive {
                        // In the shade of the pit walls.
                        let c = uniform_variation(ui);
                        Color::new(c.r * 0.86, c.g * 0.86, c.b * 0.84, 1.0)
                    } else {
                        uniform_variation(ui)
                    },
                    DrawTextureParams {
                        dest_size: Some(vec2(ow, oh)),
                        ..Default::default()
                    },
                );
            }
            assets.unbind_shader();
        }
    }

    // Separate rotating tank turret sprite (with authentic 2-frame recoil animation & exact pre-baked hull alignment)!
    if u.alive {
        if let Some(ref tur_eob) = u.turret_eob_path {
            let tanim = u.turret_anim_name();
            let t_res = assets
                .get_eob(pak, tur_eob)
                .and_then(|e| e.resolve_anim(&tanim));
            if let Some((tcp, ox, oy)) = t_res {
                if let Some((tex, ow, oh)) = assets.get_sprite(pak, &tcp).and_then(|s| {
                    if s.frames.is_empty() {
                        None
                    } else {
                        let fidx = if u.anim_state == crate::game::unit::AnimState::Shoot && s.frames.len() > 1 {
                            if u.anim_elapsed < (u.anim_duration * 0.55) {
                                1
                            } else {
                                0
                            }
                        } else {
                            0
                        };
                        Some((s.frames[fidx].clone(), s.orig_w, s.orig_h))
                    }
                }) {
                    assets.bind_hd_shader_ex(&tex, false, false, 0.24);
                    draw_texture_ex(
                        &tex,
                        u.x - ow * 0.5 + ox,
                        vy - oh * 0.5 + oy,
                        WHITE,
                        DrawTextureParams {
                            dest_size: Some(vec2(ow, oh)),
                            ..Default::default()
                        },
                    );
                    assets.unbind_shader();
                }
            }
        }
    }

    if !u.alive {
        return;
    }

    // Overhead unit tag drawn at a constant on-screen size (it no longer balloons when zoomed in):
    // framed enamel HP gauge in the side's colour with quarter ticks, AP pips (one per 5 AP) for
    // your own units, a cyan watch-cone glyph when on Overwatch and an amber diamond when pinned.
    let k = 1.0 / zoom.max(0.1); // one screen pixel in world units
    let bw = if u.is_vehicle { 40.0 } else { 26.0 } * k;
    let hh = 4.0 * k;
    let lift = if u.is_vehicle { 34.0 } else { 22.0 };
    let by = vy - lift - 4.0 * k;
    let x0 = u.x - bw * 0.5;
    let hp_frac = (u.hp as f32 / u.max_hp.max(1) as f32).clamp(0.0, 1.0);
    let fac_col = if u.is_vehicle && u.passengers.is_empty() {
        Color::new(0.62, 0.64, 0.62, 1.0) // Unmanned neutral vehicle/emplacement
    } else if u.faction == Faction::Allies {
        if u.is_ai_controlled {
            Color::new(0.97, 0.84, 0.26, 1.0) // Friendly Allied NPC (yellow per id_0123!)
        } else {
            Color::new(0.34, 0.86, 0.38, 1.0)
        }
    } else {
        Color::new(0.94, 0.28, 0.22, 1.0)
    };
    let own = u.faction == world.view_faction() && u.is_operational();
    let tag_h = if own { hh + 4.0 * k } else { hh };
    // Frame: soft shadow, black rim, thin light rim.
    draw_rectangle(x0 - 1.0 * k, by - 1.0 * k + 1.0 * k, bw + 2.0 * k, tag_h + 2.0 * k, Color::new(0.0, 0.0, 0.0, 0.35));
    draw_rectangle(x0 - 1.0 * k, by - 1.0 * k, bw + 2.0 * k, tag_h + 2.0 * k, Color::new(0.03, 0.03, 0.025, 0.92));
    draw_rectangle(x0, by, bw, hh, Color::new(0.14, 0.13, 0.11, 0.95));
    let fw = bw * hp_frac;
    if fw > 0.0 {
        draw_rectangle(x0, by, fw, hh, Color::new(fac_col.r * 0.62, fac_col.g * 0.62, fac_col.b * 0.62, 1.0));
        draw_rectangle(x0, by, fw, hh * 0.55, fac_col);
        draw_rectangle(x0, by + hh * 0.12, fw, hh * 0.18, Color::new(1.0, 1.0, 1.0, 0.30));
    }
    for q in 1..4 {
        let tx = x0 + bw * q as f32 * 0.25;
        draw_rectangle(tx - 0.5 * k, by, 1.0 * k, hh, Color::new(0.0, 0.0, 0.0, 0.55));
    }
    if own {
        // AP pips: one segment per 5 AP of the unit's maximum.
        let segs = ((u.max_ap.max(1) as f32) / 5.0).ceil().max(1.0) as i32;
        let gap = 1.0 * k;
        let sw_ = (bw - gap * (segs - 1) as f32) / segs as f32;
        let py_ = by + hh + 1.0 * k;
        for i in 0..segs {
            let lo = i * 5;
            let fill = ((u.ap - lo) as f32 / 5.0).clamp(0.0, 1.0);
            let sx_ = x0 + i as f32 * (sw_ + gap);
            draw_rectangle(sx_, py_, sw_, 2.5 * k, Color::new(0.18, 0.16, 0.10, 0.95));
            if fill > 0.0 {
                draw_rectangle(sx_, py_, sw_ * fill, 2.5 * k, Color::new(1.0, 0.86, 0.30, 1.0));
            }
        }
        if u.can_overwatch(db) && world.selected_unit != Some(ui) {
            // Little watch cone glyph to the right of the tag.
            let cx = x0 + bw + 4.0 * k;
            let cy = by + tag_h * 0.5;
            draw_triangle(vec2(cx - 0.5 * k, cy + 0.5 * k), vec2(cx + 7.5 * k, cy - 3.5 * k), vec2(cx + 7.5 * k, cy + 4.5 * k), Color::new(0.0, 0.0, 0.0, 0.6));
            draw_triangle(vec2(cx - 1.0 * k, cy), vec2(cx + 7.0 * k, cy - 4.0 * k), vec2(cx + 7.0 * k, cy + 4.0 * k), Color::new(0.30, 0.92, 0.98, 0.95));
            draw_circle(cx - 1.0 * k, cy, 1.6 * k, Color::new(0.85, 1.0, 1.0, 1.0));
        }
    }
    if u.suppressed {
        let cx = x0 - 5.0 * k;
        let cy = by + tag_h * 0.5;
        draw_poly(cx, cy, 4, 3.8 * k, 45.0, Color::new(0.0, 0.0, 0.0, 0.7));
        draw_poly(cx, cy, 4, 3.0 * k, 45.0, Color::new(1.0, 0.76, 0.16, 1.0));
    }
}

/// Subtle per-soldier uniform/skin tone variation (faded, re-dyed or dirtier kit) so a squad
/// doesn't look like identical clones. Deterministic per unit slot, within ±4 % per channel.
fn uniform_variation(ui: usize) -> Color {
    let h = (ui as u32).wrapping_mul(2_654_435_761).rotate_left(13) ^ 0x9E37_79B9;
    let f = |shift: u32| ((h >> shift) & 0xFF) as f32 / 255.0;
    let bright = 0.95 + f(0) * 0.07;
    let warm = (f(8) - 0.5) * 0.05;
    let green = (f(16) - 0.5) * 0.04;
    Color::new(bright + warm, bright + green, bright - warm * 0.8, 1.0)
}

thread_local! {
    static SILHOUETTE_MAT: Option<Material> = load_material(
        ShaderSource::Glsl {
            vertex: SILHOUETTE_VERTEX,
            fragment: SILHOUETTE_FRAGMENT,
        },
        MaterialParams {
            pipeline_params: PipelineParams {
                color_blend: Some(miniquad::BlendState::new(
                    miniquad::Equation::Add,
                    miniquad::BlendFactor::Value(miniquad::BlendValue::SourceAlpha),
                    miniquad::BlendFactor::OneMinusValue(miniquad::BlendValue::SourceAlpha),
                )),
                ..Default::default()
            },
            ..Default::default()
        },
    )
    .ok();
}

const SILHOUETTE_VERTEX: &str = r#"#version 100
attribute vec3 position;
attribute vec2 texcoord;
attribute vec4 color0;
varying highp vec2 uv;
varying lowp vec4 color;
uniform mat4 Model;
uniform mat4 Projection;
void main() {
    gl_Position = Projection * Model * vec4(position, 1.0);
    color = color0 / 255.0;
    uv = texcoord;
}
"#;

/// Solid-colour silhouette: RGB from the vertex colour, alpha from the texture.
const SILHOUETTE_FRAGMENT: &str = r#"#version 100
precision highp float;
varying highp vec2 uv;
varying lowp vec4 color;
uniform sampler2D Texture;
void main() {
    float a = texture2D(Texture, uv).a;
    gl_FragColor = vec4(color.rgb, a * color.a);
}
"#;

/// Thin outline behind a soldier sprite: dark for readability against busy terrain, and a pulsing
/// faction-coloured rim on the selected soldier (green own squad / yellow allied NPC / red enemy).
/// Offsets are in screen pixels, so the line stays ~1 px thick at any zoom.
#[allow(clippy::too_many_arguments)]
fn draw_soldier_outline(world: &BattleWorld, u: &Unit, ui: usize, tex: &Texture2D, x: f32, y: f32, w: f32, h: f32, zoom: f32) {
    let selected = world.selected_unit == Some(ui);
    let px = 1.0 / zoom.max(0.25);
    let (col, thick) = if selected {
        let pulse = 0.70 + 0.30 * (get_time() as f32 * 4.0).sin();
        let c = if u.faction == Faction::Allies {
            if u.is_ai_controlled {
                Color::new(1.0, 0.86, 0.30, 0.85 * pulse)
            } else {
                Color::new(0.45, 1.0, 0.50, 0.85 * pulse)
            }
        } else {
            Color::new(1.0, 0.32, 0.26, 0.85 * pulse)
        };
        (c, 1.6 * px)
    } else {
        (Color::new(0.03, 0.03, 0.02, 0.42), px)
    };
    SILHOUETTE_MAT.with(|m| {
        let Some(mat) = m else { return };
        gl_use_material(mat);
        for (dx, dy) in [(-thick, 0.0), (thick, 0.0), (0.0, -thick), (0.0, thick)] {
            draw_texture_ex(
                tex,
                x + dx,
                y + dy,
                col,
                DrawTextureParams {
                    dest_size: Some(vec2(w, h)),
                    ..Default::default()
                },
            );
        }
        gl_use_default_material();
    });
}

/// Persistent blood on the ground: irregular splats for hits, slowly spreading pools under corpses.
fn draw_blood_decals(world: &BattleWorld, cam_x: f32, cam_vy: f32, half_w: f32, half_h: f32) {
    let hash = |seed: u32, k: u32| {
        let mut h = seed.wrapping_mul(747_796_405).wrapping_add(k.wrapping_mul(2_891_336_453));
        h ^= h >> 15;
        h = h.wrapping_mul(2_246_822_519);
        h ^= h >> 13;
        (h & 0xFFFF) as f32 / 65535.0
    };
    for d in &world.blood_decals {
        let vy = d.y * ISO_Y;
        if (d.x - cam_x).abs() > half_w + 20.0 || (vy - cam_vy).abs() > half_h + 20.0 {
            continue;
        }
        // Blood is only shown where the viewer can currently see (no information leak through fog).
        if !world.is_world_visible(d.x, d.y) {
            continue;
        }
        let grow = if d.is_pool { (d.age / 2.5).clamp(0.15, 1.0).sqrt() } else { (d.age / 0.12).clamp(0.3, 1.0) };
        let r = d.size * grow;
        // Many small, very translucent blobs: overlaps build a darker core with soft ragged edges
        // instead of a few hard-edged circles.
        let blob = Color::new(0.26, 0.035, 0.025, 0.30);
        draw_ellipse(d.x, vy, r * 0.75, r * 0.75 * ISO_Y, 0.0, blob);
        let blobs = if d.is_pool { 9 } else { 6 };
        for k in 0..blobs {
            let a = hash(d.seed, k) * std::f32::consts::TAU;
            let dist = r * (0.15 + hash(d.seed, k + 10) * 0.65);
            let br = r * (0.22 + hash(d.seed, k + 20) * 0.30);
            draw_ellipse(d.x + a.cos() * dist, vy + a.sin() * dist * ISO_Y, br, br * ISO_Y, 0.0, blob);
        }
        if !d.is_pool {
            // Fine spatter flung outwards
            for k in 0..5 {
                let a = hash(d.seed, k + 40) * std::f32::consts::TAU;
                let dist = r * (1.2 + hash(d.seed, k + 50) * 1.3);
                let dr = 0.4 + hash(d.seed, k + 60) * 0.6;
                draw_circle(d.x + a.cos() * dist, vy + a.sin() * dist * ISO_Y, dr, Color::new(0.26, 0.035, 0.025, 0.55));
            }
        } else {
            // Faint wet sheen on fresh pools
            draw_ellipse(d.x - r * 0.12, vy - r * 0.08, r * 0.30, r * 0.30 * ISO_Y * 0.7, 0.0, Color::new(0.55, 0.10, 0.08, 0.18));
        }
    }
}

/// Draws a sprite's silhouette as a soft cast shadow, sheared back-and-right from its ground line.
///
/// The sprite's ground row (`top_y + feet`) stays in place; rows above it are squashed vertically
/// (`squash` = shadow height / sprite height) and slid to the right by up to `dx` pixels at the top.
/// Most of the shadow sits behind the object itself, so only the part sticking out is visible:
/// a fence casts a fence-shaped shadow, a tree its canopy, barbed wire its coils — never a round blob.
/// Two slightly offset passes at partial alpha soften the hard pixel edges.
#[allow(clippy::too_many_arguments)]
fn draw_projected_shadow(
    tex: &Texture2D,
    x: f32,
    top_y: f32,
    w: f32,
    h: f32,
    feet: f32,
    dx: f32,
    squash: f32,
    alpha: f32,
) {
    if w <= 0.0 || h <= 0.0 || alpha <= 0.0 {
        return;
    }
    let feet = feet.clamp(1.0, h);
    let base_y = top_y + feet;
    let v_max = (feet / h).clamp(0.0, 1.0);
    let top = base_y - feet * squash;
    for (ox, oy, a) in [(0.0f32, 0.0f32, alpha * 0.62), (1.4, 0.9, alpha * 0.48)] {
        let col: [u8; 4] = Color::new(0.0, 0.0, 0.0, a).into();
        let v = |px: f32, py: f32, u: f32, vv: f32| Vertex {
            position: vec3(px + ox, py + oy, 0.0),
            uv: vec2(u, vv),
            color: col,
            normal: vec4(0.0, 0.0, 1.0, 0.0),
        };
        let mesh = Mesh {
            vertices: vec![
                v(x, base_y, 0.0, v_max),     // ground row, left
                v(x + w, base_y, 1.0, v_max), // ground row, right
                v(x + w + dx, top, 1.0, 0.0), // sprite top, sheared right & squashed
                v(x + dx, top, 0.0, 0.0),
            ],
            indices: vec![0, 1, 2, 0, 2, 3],
            texture: Some(tex.clone()),
        };
        draw_mesh(&mesh);
    }
}

fn draw_cursor_pill(assets: &RenderAssets, cx: f32, cy: f32, text: &str, bg: Color) {
    let fnt = assets.font_bold.as_ref().or(assets.font_regular.as_ref());
    let scale = 15.0 / 16.0;
    let dims = measure_text(text, fnt, 16, scale);
    let pw = dims.width + 20.0;
    let ph = 26.0;
    let x = (cx - pw * 0.5).clamp(8.0, screen_width() - pw - 8.0);
    let y = (cy - ph * 0.5).clamp(52.0, screen_height() - 184.0);
    draw_rectangle(x, y, pw, ph, bg);
    draw_rectangle_lines(x, y, pw, ph, 1.5, Color::new(0.92, 0.86, 0.68, 0.88));
    draw_text_ex(
        text,
        (x + 10.0).round(),
        (y + 18.0).round(),
        TextParams {
            font: fnt,
            font_size: 16,
            font_scale: scale,
            color: WHITE,
            ..Default::default()
        },
    );
}

// ---------------------------------------------------------------------------------------------
// Contact shadows (ambient occlusion) and bloom
// ---------------------------------------------------------------------------------------------

/// Soft dark fringe along the ground footprint (`cover_polys`) of every prop: a vertex-coloured
/// gradient strip from the footprint edge (dark) outwards to transparent, so buildings, walls and
/// sandbags look seated on the ground instead of pasted on it.
fn draw_contact_ao(world: &BattleWorld, cam_x: f32, cam_vy: f32, half_w: f32, half_h: f32) {
    let mut verts: Vec<macroquad::models::Vertex> = Vec::new();
    let mut idx: Vec<u16> = Vec::new();
    let flush = |verts: &mut Vec<macroquad::models::Vertex>, idx: &mut Vec<u16>| {
        if !idx.is_empty() {
            draw_mesh(&Mesh { vertices: std::mem::take(verts), indices: std::mem::take(idx), texture: None });
        }
    };
    for p in &world.props {
        let vy = p.y * ISO_Y;
        if (p.x - cam_x).abs() > half_w || (vy - cam_vy).abs() > half_h {
            continue;
        }
        // Elevated / walk-under / flat walkable structures don't touch the ground with walls.
        if p.z > 0.0 || p.is_overhead || (p.cover_height <= 8 && p.radius >= 60.0) {
            continue;
        }
        let strength = if p.destroyed { 0.55 } else { 1.0 };
        for (pts, z_base, height) in &p.cover_polys {
            let n = pts.len();
            if n < 3 || *z_base > 0 || *height <= 2 {
                continue;
            }
            let v: Vec<(f32, f32)> = pts.iter().map(|&(x, y)| (x, y * ISO_Y)).collect();
            let area: f32 = (0..n).map(|i| {
                let (a, b) = (v[i], v[(i + 1) % n]);
                a.0 * b.1 - b.0 * a.1
            }).sum();
            if area.abs() < 4.0 {
                continue;
            }
            let orient = area.signum();
            let reach = (5.0 + *height as f32 * 0.16).clamp(5.0, 15.0);
            let dark = 0.46 * strength;
            if verts.len() + n * 2 > 60000 {
                flush(&mut verts, &mut idx);
            }
            let base = verts.len() as u16;
            for i in 0..n {
                let (prev, cur, next) = (v[(i + n - 1) % n], v[i], v[(i + 1) % n]);
                // Outward normals of the two adjacent edges, averaged (mitre clamped).
                let edge_n = |a: (f32, f32), b: (f32, f32)| {
                    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
                    let l = (dx * dx + dy * dy).sqrt().max(1e-3);
                    (dy / l * orient, -dx / l * orient)
                };
                let (n1, n2) = (edge_n(prev, cur), edge_n(cur, next));
                let (mut nx, mut ny) = (n1.0 + n2.0, n1.1 + n2.1);
                let l = (nx * nx + ny * ny).sqrt();
                if l < 1e-3 {
                    nx = n1.0;
                    ny = n1.1;
                } else {
                    let dot = (nx / l) * n1.0 + (ny / l) * n1.1;
                    let mitre = (1.0 / dot.max(0.5)).min(2.0);
                    nx = nx / l * mitre;
                    ny = ny / l * mitre;
                }
                verts.push(macroquad::models::Vertex::new(
                    cur.0 - nx * 1.5, cur.1 - ny * 1.5, 0.0, 0.0, 0.0, Color::new(0.03, 0.025, 0.02, dark),
                ));
                verts.push(macroquad::models::Vertex::new(
                    cur.0 + nx * reach, cur.1 + ny * reach, 0.0, 0.0, 0.0, Color::new(0.03, 0.025, 0.02, 0.0),
                ));
            }
            for i in 0..n as u16 {
                let j = (i + 1) % n as u16;
                let (a, b, c, d) = (base + i * 2, base + i * 2 + 1, base + j * 2, base + j * 2 + 1);
                idx.extend_from_slice(&[a, b, d, a, d, c]);
            }
        }
    }
    flush(&mut verts, &mut idx);
}

thread_local! {
    /// Smooth radial falloff (white RGB, alpha = glow profile) used for every bloom sprite.
    static GLOW_TEX: Texture2D = {
        const N: usize = 128;
        let mut bytes = vec![0u8; N * N * 4];
        for y in 0..N {
            for x in 0..N {
                let dx = (x as f32 + 0.5) / N as f32 * 2.0 - 1.0;
                let dy = (y as f32 + 0.5) / N as f32 * 2.0 - 1.0;
                let r = (dx * dx + dy * dy).sqrt().min(1.0);
                // Bright core + long soft tail (sum of two falloffs), zero at the rim.
                let a = ((1.0 - r).powf(3.0) * 0.75 + (1.0 - r * r).max(0.0).powf(2.0) * 0.25).clamp(0.0, 1.0);
                let i = (y * N + x) * 4;
                bytes[i..i + 3].copy_from_slice(&[255, 255, 255]);
                bytes[i + 3] = (a * 255.0).round() as u8;
            }
        }
        let t = Texture2D::from_rgba8(N as u16, N as u16, &bytes);
        t.set_filter(FilterMode::Linear);
        t
    };

    /// Additive blend (src * alpha + dst): light adds up, never darkens.
    static ADDITIVE_MAT: Option<Material> = load_material(
        ShaderSource::Glsl { vertex: SILHOUETTE_VERTEX, fragment: ADDITIVE_FRAGMENT },
        MaterialParams {
            pipeline_params: PipelineParams {
                color_blend: Some(miniquad::BlendState::new(
                    miniquad::Equation::Add,
                    miniquad::BlendFactor::Value(miniquad::BlendValue::SourceAlpha),
                    miniquad::BlendFactor::One,
                )),
                ..Default::default()
            },
            ..Default::default()
        },
    )
    .ok();
}

const ADDITIVE_FRAGMENT: &str = r#"#version 100
precision highp float;
varying highp vec2 uv;
varying lowp vec4 color;
uniform sampler2D Texture;
void main() {
    gl_FragColor = texture2D(Texture, uv) * color;
}
"#;

fn draw_bloom(world: &BattleWorld, cam_x: f32, cam_vy: f32, half_w: f32, half_h: f32) {
    // (x, view_y, radius, colour with alpha = intensity)
    let mut glows: Vec<(f32, f32, f32, Color)> = Vec::new();
    for ex in &world.explosions {
        let t = 1.0 - (ex.timer / ex.max_time).clamp(0.0, 1.0);
        let k = (1.0 - t).powf(1.4);
        if k < 0.02 {
            continue;
        }
        let vy = ex.y * ISO_Y - ex.max_radius * 0.25;
        // Wide warm halo + tighter hot core.
        glows.push((ex.x, vy, ex.max_radius * (2.4 + t * 0.8), Color::new(1.0, 0.55, 0.18, 0.55 * k)));
        glows.push((ex.x, vy, ex.max_radius * (1.0 + t * 0.5), Color::new(1.0, 0.85, 0.55, 0.65 * k)));
    }
    for mf in &world.muzzle_flashes {
        let a = (mf.timer / mf.max_time).clamp(0.0, 1.0);
        if a < 0.05 {
            continue;
        }
        let vy = mf.y * ISO_Y - 8.0;
        let (cx, cy) = (mf.x + mf.dx * mf.size * 0.5, vy + mf.dy * mf.size * 0.5 * ISO_Y);
        if mf.is_flame {
            glows.push((cx, cy, mf.size * 4.2, Color::new(1.0, 0.45, 0.12, 0.55 * a)));
        } else {
            glows.push((cx, cy, mf.size * 3.2, Color::new(1.0, 0.80, 0.42, 0.45 * a)));
        }
    }
    for proj in &world.projectiles {
        if proj.is_arc {
            continue;
        }
        let p = 1.0 - (proj.timer / proj.max_time).clamp(0.0, 1.0);
        let gx = proj.x0 + (proj.x1 - proj.x0) * p;
        let gy = (proj.y0 + (proj.y1 - proj.y0) * p) * ISO_Y - 8.0;
        glows.push((gx, gy, 26.0, Color::new(1.0, 0.6, 0.2, 0.5)));
    }
    glows.retain(|g| (g.0 - cam_x).abs() < half_w + g.2 && (g.1 - cam_vy).abs() < half_h + g.2);
    if glows.is_empty() {
        return;
    }
    GLOW_TEX.with(|tex| {
        ADDITIVE_MAT.with(|m| {
            let Some(mat) = m else { return };
            gl_use_material(mat);
            for (x, y, r, col) in glows {
                draw_texture_ex(
                    tex,
                    x - r,
                    y - r * 0.85,
                    col,
                    DrawTextureParams { dest_size: Some(vec2(r * 2.0, r * 1.7)), ..Default::default() },
                );
            }
            gl_use_default_material();
        });
    });
}

/// Dev-only visual A/B switches (environment variables, read once).
fn dbg_env(name: &'static str) -> bool {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    static CACHE: OnceLock<Mutex<HashMap<&'static str, bool>>> = OnceLock::new();
    let m = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    *m.lock().unwrap().entry(name).or_insert_with(|| std::env::var_os(name).is_some())
}
