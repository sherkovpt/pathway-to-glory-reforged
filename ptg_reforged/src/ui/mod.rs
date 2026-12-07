use crate::assets::gamedata::{GameDatabase, GameLanguage};
use crate::assets::pak::PakArchive;
use crate::game::campaign::{CampaignSave, MissionDebriefSummary};
use crate::game::unit::{Faction, Stance};
use crate::game::world::{BattleOutcome, BattleWorld, GameMode};
use crate::render::battle_renderer::{ActionMode, BattleCamera};
use crate::render::RenderAssets;
use macroquad::prelude::*;
use std::sync::atomic::{AtomicBool, Ordering};

pub(crate) mod skin;
use skin::Shape;

static UI_SUPPRESS_HOVER: AtomicBool = AtomicBool::new(false);

fn set_ui_hover_suppressed(v: bool) {
    UI_SUPPRESS_HOVER.store(v, Ordering::Relaxed);
}

fn ui_hover_suppressed() -> bool {
    UI_SUPPRESS_HOVER.load(Ordering::Relaxed)
}

/// Draws a texture aspect-preserving (center-cropped cover) inside `(x, y, w, h)` so UI plates/maps
/// (`Header.tc`, `Header2.tc`, `Game-overlay.tc`, `Bg.tc`, `sp*_briefing.tc`, `mp-*.tc`) NEVER stretch!
fn draw_texture_cover(tex: &Texture2D, x: f32, y: f32, w: f32, h: f32, tint: Color) {
    let tw = tex.width().max(1.0);
    let th = tex.height().max(1.0);
    let dst_aspect = (w / h.max(1.0)).max(0.05);
    let src_aspect = tw / th;
    let source = if src_aspect > dst_aspect {
        let sw = (th * dst_aspect).clamp(1.0, tw);
        Rect::new((tw - sw) * 0.5, 0.0, sw, th)
    } else {
        let sh = (tw / dst_aspect).clamp(1.0, th);
        Rect::new(0.0, (th - sh) * 0.5, tw, sh)
    };
    draw_texture_ex(
        tex,
        x,
        y,
        tint,
        DrawTextureParams {
            dest_size: Some(vec2(w, h)),
            source: Some(source),
            ..Default::default()
        },
    );
}

// Authentic Pathway to Glory WWII weathered sepia-parchment, khaki steel & brass palette (sampled from Bg.tc & 2line-over-badge.tc)
pub const COL_BG_DARK: Color = Color::new(0.08, 0.08, 0.06, 0.94);
pub const COL_PANEL: Color = Color::new(0.13, 0.12, 0.09, 0.91);
pub const COL_PANEL_ALT: Color = Color::new(0.18, 0.16, 0.12, 0.94);
pub const COL_BORDER: Color = Color::new(0.62, 0.56, 0.40, 0.90);
pub const COL_BORDER_INNER: Color = Color::new(0.05, 0.05, 0.04, 0.78);
pub const COL_GOLD: Color = Color::new(0.95, 0.80, 0.36, 1.0);
pub const COL_TEXT: Color = Color::new(0.95, 0.93, 0.86, 1.0);
pub const COL_DARK_INK: Color = Color::new(0.09, 0.09, 0.07, 1.0);
pub const COL_MUTED: Color = Color::new(0.74, 0.71, 0.61, 1.0);
pub const COL_BTN: Color = Color::new(0.20, 0.19, 0.14, 0.95);
pub const COL_BTN_HOV: Color = Color::new(0.32, 0.30, 0.22, 0.98);
pub const COL_BTN_ACTIVE: Color = Color::new(0.56, 0.43, 0.14, 0.98);
pub const COL_RED_BTN: Color = Color::new(0.52, 0.16, 0.12, 0.96);

fn pick_font_and_base(assets: &RenderAssets, bold: bool, target_px: u16) -> (Option<&Font>, u16, f32) {
    let (font, use_bold_sizes) = if bold {
        if assets.font_bold.is_some() {
            (assets.font_bold.as_ref(), true)
        } else {
            (assets.font_regular.as_ref(), false)
        }
    } else if assets.font_regular.is_some() {
        (assets.font_regular.as_ref(), false)
    } else {
        (assets.font_bold.as_ref(), true)
    };
    let base = if use_bold_sizes {
        if target_px <= 18 {
            16
        } else if target_px <= 28 {
            24
        } else {
            36
        }
    } else if target_px <= 18 {
        16
    } else {
        22
    };
    (font, base, target_px as f32 / base as f32)
}

fn measure_ui(assets: &RenderAssets, text: &str, bold: bool, target_px: u16) -> TextDimensions {
    let (font, base, scale) = pick_font_and_base(assets, bold, target_px);
    measure_text(text, font, base, scale)
}

fn draw_ui_text_raw(
    assets: &RenderAssets,
    text: &str,
    x: f32,
    y: f32,
    bold: bool,
    target_px: u16,
    color: Color,
) {
    let (font, base, scale) = pick_font_and_base(assets, bold, target_px);
    draw_text_ex(
        text,
        x.round(),
        y.round(),
        TextParams {
            font,
            font_size: base,
            font_scale: scale,
            color,
            ..Default::default()
        },
    );
}

/// Draws text guaranteed to fit cleanly inside `max_w` using ONLY fixed pre-baked font atlas sizes.
pub fn draw_text_fit(
    assets: &RenderAssets,
    text: &str,
    x: f32,
    y: f32,
    max_w: f32,
    ideal_size: u16,
    min_size: u16,
    bold: bool,
    color: Color,
) {
    if max_w <= 12.0 || text.is_empty() {
        return;
    }
    let mut sz = ideal_size;
    while sz > min_size && measure_ui(assets, text, bold, sz).width > max_w {
        sz -= 1;
    }
    if measure_ui(assets, text, bold, sz).width <= max_w {
        draw_ui_text_raw(assets, text, x, y, bold, sz, color);
        return;
    }
    // Graceful truncation with ellipsis so text NEVER escapes its box
    let mut clipped = String::new();
    for ch in text.chars() {
        let mut test = clipped.clone();
        test.push(ch);
        test.push_str("...");
        if measure_ui(assets, &test, bold, sz).width > max_w {
            break;
        }
        clipped.push(ch);
    }
    clipped.push_str("...");
    draw_ui_text_raw(assets, &clipped, x, y, bold, sz, color);
}

/// Centered single-line text strictly fitted inside `[x .. x + w]`.
pub fn draw_text_centered_fit(
    assets: &RenderAssets,
    text: &str,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    ideal_size: u16,
    min_size: u16,
    bold: bool,
    color: Color,
) {
    let max_w = (w - 16.0).max(16.0);
    let mut sz = ideal_size;
    while sz > min_size && measure_ui(assets, text, bold, sz).width > max_w {
        sz -= 1;
    }
    let display = if measure_ui(assets, text, bold, sz).width <= max_w {
        text.to_string()
    } else {
        let mut s = String::new();
        for ch in text.chars() {
            let mut t = s.clone();
            t.push(ch);
            t.push_str("...");
            if measure_ui(assets, &t, bold, sz).width > max_w {
                break;
            }
            s.push(ch);
        }
        s.push_str("...");
        s
    };
    let dims = measure_ui(assets, &display, bold, sz);
    let tx = x + (w - dims.width) * 0.5;
    let ty = y + (h + dims.offset_y * 0.72) * 0.5;
    draw_ui_text_raw(assets, &display, tx, ty, bold, sz, color);
}

pub fn draw_panel(x: f32, y: f32, w: f32, h: f32) {
    skin::dark_panel(x, y, w, h);
}

pub fn ui_button(
    assets: &RenderAssets,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    label: &str,
    active: bool,
    danger: bool,
    left_align: bool,
) -> bool {
    let (mx, my) = mouse_position();
    let hov = !ui_hover_suppressed() && mx >= x && mx <= x + w && my >= y && my <= y + h;
    let tint = if active {
        Color::new(0.98, 0.84, 0.44, 1.0)
    } else if danger {
        if hov {
            Color::new(0.95, 0.42, 0.34, 1.0)
        } else {
            Color::new(0.74, 0.30, 0.25, 1.0)
        }
    } else if hov {
        Color::new(0.66, 0.63, 0.54, 1.0)
    } else {
        Color::new(0.40, 0.39, 0.33, 0.98)
    };
    skin::concrete_plate(Shape::Rect, x, y, w, h, tint, true);
    if hov && !active {
        draw_rectangle(x + 3.0, y + 4.0, 3.0, h - 8.0, COL_GOLD);
    }

    let ideal_sz = if h >= 48.0 {
        20u16
    } else if h >= 34.0 {
        16u16
    } else {
        14u16
    };
    let min_sz = ideal_sz.saturating_sub(4).max(11);
    let col = if active { COL_DARK_INK } else if hov { WHITE } else { COL_TEXT };
    let shadow = if active { Color::new(1.0, 0.95, 0.80, 0.35) } else { Color::new(0.03, 0.03, 0.02, 0.85) };
    if left_align {
        let dims = measure_ui(assets, "Ag", true, ideal_sz);
        let ty = y + (h + dims.offset_y * 0.72) * 0.5;
        draw_text_fit(assets, label, x + 13.0, ty + 1.0, w - 24.0, ideal_sz, min_sz, true, shadow);
        draw_text_fit(assets, label, x + 12.0, ty, w - 24.0, ideal_sz, min_sz, true, col);
    } else {
        draw_text_centered_fit(assets, label, x + 1.0, y + 1.0, w, h, ideal_sz, min_sz, true, shadow);
        draw_text_centered_fit(assets, label, x, y, w, h, ideal_sz, min_sz, true, col);
    }
    hov && is_mouse_button_pressed(MouseButton::Left)
}

/// Draws wrapped paragraphs strictly clipped inside `[x..x+max_w, y..y+max_h]` with optional scroll offset!
fn draw_wrapped_text_clipped(
    assets: &RenderAssets,
    text: &str,
    x: f32,
    y: f32,
    max_w: f32,
    max_h: f32,
    font_sz: u16,
    scroll_lines: usize,
    col: Color,
) -> usize {
    let mut lines: Vec<String> = Vec::new();
    for para in text.lines() {
        let trimmed = para.trim();
        if trimmed.is_empty() {
            lines.push(String::new());
            continue;
        }
        let mut cur = String::new();
        for word in trimmed.split_whitespace() {
            let test = if cur.is_empty() {
                word.to_string()
            } else {
                format!("{} {}", cur, word)
            };
            if measure_ui(assets, &test, false, font_sz).width > max_w && !cur.is_empty() {
                lines.push(cur);
                cur = word.to_string();
            } else {
                cur = test;
            }
        }
        if !cur.is_empty() {
            lines.push(cur);
        }
    }

    let line_h = (font_sz as f32) * 1.38;
    let max_visible = ((max_h / line_h).floor() as usize).max(1);
    let start = scroll_lines.min(lines.len().saturating_sub(max_visible));
    let mut cy = y + font_sz as f32;
    for l in lines.iter().skip(start).take(max_visible) {
        if cy > y + max_h {
            break;
        }
        if !l.is_empty() {
            draw_ui_text_raw(assets, l, x, cy, false, font_sz, col);
        }
        cy += line_h;
    }
    lines.len().saturating_sub(max_visible)
}

/// Draws crisp shadowed single-line text fitted inside `max_w` (authentic Pathway to Glory white-on-stone HUD lettering!).
fn draw_text_shadow_fit(
    assets: &RenderAssets,
    text: &str,
    x: f32,
    y: f32,
    max_w: f32,
    ideal_size: u16,
    min_size: u16,
    bold: bool,
    color: Color,
) {
    draw_text_fit(
        assets,
        text,
        x + 1.0,
        y + 1.0,
        max_w,
        ideal_size,
        min_size,
        bold,
        Color::new(0.03, 0.03, 0.02, color.a * 0.90),
    );
    draw_text_fit(assets, text, x, y, max_w, ideal_size, min_size, bold, color);
}

/// Authentic Pathway to Glory weathered cast-stone / olive-steel chassis panel
/// textured with real `images/menu/ingame/Game-overlay.tc`, `Game-car-overlay.tc`, or `Header.tc`
/// and finished with classic embossed 3D top-left catch-light / bottom-right shadow bevels!
fn draw_ptg_stone_plate(
    _pak: &PakArchive,
    _assets: &mut RenderAssets,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    _tex_path: &str,
    tint: Color,
) {
    // HD procedural concrete (the 176 px original chassis textures smeared when stretched).
    skin::concrete_plate(Shape::Rect, x, y, w, h, tint, false);
    // Classic PtG embossed stone-steel 3D bevel (bright top/left rim, dark bottom/right rim)
    draw_line(x, y + 0.5, x + w, y + 0.5, 1.5, Color::new(0.86, 0.83, 0.72, 0.55));
    draw_line(x + 0.5, y, x + 0.5, y + h, 1.5, Color::new(0.82, 0.79, 0.68, 0.45));
    draw_line(x, y + h - 0.5, x + w, y + h - 0.5, 1.8, Color::new(0.07, 0.07, 0.05, 0.88));
    draw_line(x + w - 0.5, y, x + w - 0.5, y + h, 1.8, Color::new(0.07, 0.07, 0.05, 0.88));
}

/// Authentic stamped recessed well inside the Pathway to Glory stone-steel HUD (`gameoverlay-help.tc`).
fn draw_ptg_recessed_well(x: f32, y: f32, w: f32, h: f32, fill: Color) {
    skin::inset_well(x, y, w, h, fill);
}

/// Authentic weathered Pathway to Glory stone-brass tactical HUD button (`1line-badge-01.tc` / `Soldier-grid-badge.tc`).
fn ptg_hud_button(
    pak: &PakArchive,
    assets: &mut RenderAssets,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    label: &str,
    active: bool,
    danger: bool,
    left_align: bool,
) -> bool {
    let (mx, my) = mouse_position();
    let hov = !ui_hover_suppressed() && mx >= x && mx <= x + w && my >= y && my <= y + h;
    let tex_path = if w >= 120.0 {
        "images/menu/1line-badge-01.tc"
    } else {
        "images/menu/Soldier-grid-badge.tc"
    };
    let tint = if active {
        Color::new(0.98, 0.84, 0.44, 1.0)
    } else if danger {
        if hov {
            Color::new(0.95, 0.42, 0.34, 1.0)
        } else {
            Color::new(0.76, 0.30, 0.25, 1.0)
        }
    } else if hov {
        Color::new(0.82, 0.78, 0.66, 1.0)
    } else {
        Color::new(0.56, 0.54, 0.46, 0.96)
    };
    let _ = (pak, tex_path);
    skin::concrete_plate(Shape::Rect, x, y, w, h, tint, false);
    // Slight dark readability glaze so white shadowed military text is crisp on weathered stone
    draw_rectangle(
        x + 1.0,
        y + 1.0,
        w - 2.0,
        h - 2.0,
        if active {
            Color::new(0.32, 0.23, 0.04, 0.42)
        } else if danger {
            Color::new(0.28, 0.06, 0.04, 0.48)
        } else if hov {
            Color::new(0.14, 0.13, 0.09, 0.32)
        } else {
            Color::new(0.08, 0.08, 0.06, 0.46)
        },
    );
    // Authentic embossed button bevel
    let hi = if active || hov {
        Color::new(0.98, 0.88, 0.52, 0.75)
    } else {
        Color::new(0.84, 0.80, 0.68, 0.48)
    };
    let lo = Color::new(0.05, 0.05, 0.04, 0.92);
    draw_line(x, y + 0.5, x + w, y + 0.5, 1.5, hi);
    draw_line(x + 0.5, y, x + 0.5, y + h, 1.5, hi);
    draw_line(x, y + h - 0.5, x + w, y + h - 0.5, 1.5, lo);
    draw_line(x + w - 0.5, y, x + w - 0.5, y + h, 1.5, lo);

    let ideal_sz = if h >= 44.0 {
        18u16
    } else if h >= 30.0 {
        15u16
    } else {
        13u16
    };
    let min_sz = ideal_sz.saturating_sub(4).max(10);
    let col = if active {
        Color::new(1.0, 0.97, 0.82, 1.0)
    } else if hov {
        WHITE
    } else {
        Color::new(0.95, 0.93, 0.87, 1.0)
    };
    if left_align {
        let dims = measure_ui(assets, "Ag", true, ideal_sz);
        let ty = y + (h + dims.offset_y * 0.72) * 0.5;
        draw_text_shadow_fit(assets, label, x + 8.0, ty, w - 16.0, ideal_sz, min_sz, true, col);
    } else {
        draw_text_centered_fit(assets, label, x + 1.0, y + 1.0, w, h, ideal_sz, min_sz, true, Color::new(0.04, 0.04, 0.03, 0.88));
        draw_text_centered_fit(assets, label, x, y, w, h, ideal_sz, min_sz, true, col);
    }
    hov && is_mouse_button_pressed(MouseButton::Left)
}

/// Original in-game stat icon (`sprites/icons/icon_*.tc`, 4x HD-upscaled) centred at `(cx, cy)`.
/// Returns false if the icon is missing so the caller can fall back to the vector glyph.
fn draw_orig_icon(pak: &PakArchive, assets: &mut RenderAssets, path: &str, cx: f32, cy: f32, size: f32) -> bool {
    let Some(tex) = assets.get_ui_hd(pak, path) else { return false };
    let asp = tex.width() / tex.height().max(1.0);
    let (w, h) = if asp >= 1.0 { (size, size / asp) } else { (size * asp, size) };
    draw_texture_ex(&tex, cx - w * 0.5 + 1.0, cy - h * 0.5 + 1.0, Color::new(0.0, 0.0, 0.0, 0.6), DrawTextureParams { dest_size: Some(vec2(w, h)), ..Default::default() });
    draw_texture_ex(&tex, cx - w * 0.5, cy - h * 0.5, WHITE, DrawTextureParams { dest_size: Some(vec2(w, h)), ..Default::default() });
    true
}

/// Magazine readout as a row of brass cartridges (spent rounds as dark empty slots). Long
/// magazines (SMG / MG) collapse into a segmented brass strip so it stays readable.
fn draw_cartridges(x: f32, y: f32, w: f32, h: f32, mag: u32, mag_size: u32) {
    let n = mag_size.max(1);
    if n <= 12 {
        let gap = 2.0;
        let cw = ((w - gap * (n - 1) as f32) / n as f32).min(h * 0.42).max(2.0);
        for i in 0..n {
            let cx = x + i as f32 * (cw + gap);
            if i < mag {
                // Case, darker base rim, copper bullet tip with a highlight.
                draw_rectangle(cx + 0.6, y + 0.8, cw, h, Color::new(0.0, 0.0, 0.0, 0.55));
                skin::hgrad(cx, y + h * 0.34, cw, h * 0.66, Color::new(0.98, 0.82, 0.42, 1.0), Color::new(0.62, 0.46, 0.18, 1.0));
                draw_rectangle(cx, y + h - 2.0, cw, 2.0, Color::new(0.45, 0.32, 0.12, 1.0));
                skin::hgrad(cx + cw * 0.12, y + h * 0.06, cw * 0.76, h * 0.30, Color::new(0.92, 0.56, 0.36, 1.0), Color::new(0.58, 0.30, 0.18, 1.0));
                draw_rectangle(cx + cw * 0.3, y + h * 0.04, cw * 0.4, h * 0.06, Color::new(0.80, 0.46, 0.30, 1.0));
            } else {
                draw_rectangle(cx, y + h * 0.34, cw, h * 0.66, Color::new(0.05, 0.05, 0.04, 0.85));
                draw_rectangle_lines(cx, y + h * 0.34, cw, h * 0.66, 1.0, Color::new(0.50, 0.42, 0.25, 0.45));
            }
        }
    } else {
        let frac = mag as f32 / n as f32;
        let bh = (h * 0.55).max(4.0);
        skin::gauge(x, y + h - bh, w, bh, frac, Color::new(0.90, 0.72, 0.32, 1.0), (n / 5).clamp(2, 12));
    }
}

/// Miniature iconic Pathway to Glory stat icons from `gameoverlay-help.tc`:
/// #11 Green AP arrow, #10 Red HP cross, #9 Gold XP medal!
fn draw_ptg_icon_ap(cx: f32, cy: f32) {
    draw_triangle(
        vec2(cx - 5.0, cy - 4.5),
        vec2(cx - 5.0, cy + 4.5),
        vec2(cx + 5.0, cy),
        Color::new(0.36, 0.92, 0.34, 1.0),
    );
    draw_rectangle(cx - 7.0, cy - 2.0, 4.0, 4.0, Color::new(0.36, 0.92, 0.34, 1.0));
}
fn draw_ptg_icon_hp(cx: f32, cy: f32) {
    let red = Color::new(0.92, 0.24, 0.20, 1.0);
    draw_rectangle(cx - 2.0, cy - 5.5, 4.0, 11.0, red);
    draw_rectangle(cx - 5.5, cy - 2.0, 11.0, 4.0, red);
}
fn draw_ptg_icon_xp(cx: f32, cy: f32) {
    // Ribbon + bronze-gold star medal matching #9 in `gameoverlay-help.tc`
    draw_rectangle(cx - 3.5, cy - 6.0, 7.0, 4.5, Color::new(0.76, 0.28, 0.18, 1.0));
    draw_circle(cx, cy + 2.0, 4.0, Color::new(0.96, 0.82, 0.30, 1.0));
    draw_circle_lines(cx, cy + 2.0, 4.0, 1.0, Color::new(0.35, 0.25, 0.06, 0.9));
}

/// Draws a restored studio weapon photograph centered & aspect-fitted inside a recessed PtG stone-khaki socket.
fn draw_weapon_icon_framed(tex: &Texture2D, x: f32, y: f32, w: f32, h: f32, border_col: Color) {
    draw_ptg_recessed_well(x, y, w, h, Color::new(0.14, 0.14, 0.11, 0.94));
    let tw = tex.width().max(1.0);
    let th = tex.height().max(1.0);
    let pad = 2.0;
    let avail_w = (w - pad * 2.0).max(4.0);
    let avail_h = (h - pad * 2.0).max(4.0);
    let scale = (avail_w / tw).min(avail_h / th);
    let dw = tw * scale;
    let dh = th * scale;
    let dx = x + (w - dw) * 0.5;
    let dy = y + (h - dh) * 0.5;
    draw_texture_ex(
        tex,
        dx,
        dy,
        WHITE,
        DrawTextureParams {
            dest_size: Some(vec2(dw, dh)),
            ..Default::default()
        },
    );
    draw_rectangle_lines(x, y, w, h, 1.0, border_col);
}

/// Draws a portrait texture cleanly cropped/fitted inside an authentic Pathway to Glory
/// vintage WWII photograph print frame (warm off-white matte edge + dark hairline + tactical border).
fn draw_portrait_framed(tex: &Texture2D, x: f32, y: f32, w: f32, h: f32, border_col: Color) {
    let tw = tex.width().max(1.0);
    let th = tex.height().max(1.0);
    let pad = (w.min(h) * 0.032).clamp(2.0, 3.0);
    let ix = x + pad;
    let iy = y + pad;
    let iw = (w - pad * 2.0).max(8.0);
    let ih = (h - pad * 2.0).max(8.0);
    let target_aspect = iw / ih;
    let src_aspect = tw / th;
    let source = if src_aspect > target_aspect {
        let new_w = th * target_aspect;
        Rect::new((tw - new_w) * 0.5, 0.0, new_w, th)
    } else {
        let new_h = tw / target_aspect;
        Rect::new(0.0, (th - new_h) * 0.20, tw, new_h) // bias slightly toward head/eyes
    };
    // Subtle drop shadow + aged WWII cream photographic print margin (classic PtG dossier card look)
    draw_rectangle(x + 2.0, y + 2.0, w, h, Color::new(0.0, 0.0, 0.0, 0.45));
    draw_rectangle(x, y, w, h, Color::new(0.84, 0.81, 0.74, 0.96));
    draw_texture_ex(
        tex,
        ix,
        iy,
        WHITE,
        DrawTextureParams {
            dest_size: Some(vec2(iw, ih)),
            source: Some(source),
            ..Default::default()
        },
    );
    draw_rectangle_lines(ix, iy, iw, ih, 1.0, Color::new(0.10, 0.10, 0.08, 0.85));
    draw_rectangle_lines(x, y, w, h, 1.2, border_col);
}

/// Exact authentic `images/branches/*.tc` insignia patch for any soldier branch!
fn branch_icon_tc(branch: &str) -> &'static str {
    match branch {
        "medic" => "images/branches/medic.tc",
        "sniper" => "images/branches/sniper.tc",
        "heavy_armament_specialist" | "bazooka" => "images/branches/heavy.tc",
        "radio_operator" => "images/branches/radio.tc",
        "ranger" => "images/branches/ranger.tc",
        "submachinegunner" => "images/branches/smg.tc",
        "pistoleer" => "images/branches/pistol.tc",
        "scientist" => "images/branches/scientist.tc",
        _ => "images/branches/rifle.tc",
    }
}

/// Exact authentic `images/ranks/tall/Rank-us-XX.tc` / `Rank-ger-XX.tc` chevron badge!
fn rank_chevron_tc(rank: u8, faction: Faction) -> String {
    let idx = (rank as usize + 1).clamp(1, 16);
    match faction {
        Faction::Allies => format!("images/ranks/tall/Rank-us-{:02}.tc", idx),
        Faction::Axis => format!("images/ranks/tall/Rank-ger-{:02}.tc", idx),
    }
}

/// Exact authentic `images/medals/Icon-medal-us-00X.tc` ribbon icon!
fn medal_icon_tc(medal: &str) -> &'static str {
    match medal {
        "Purple Heart" => "images/medals/Icon-medal-us-001.tc",
        "Silver Star" => "images/medals/Icon-medal-us-002.tc",
        "Bronze Star" => "images/medals/Icon-medal-us-003.tc",
        "Distinguished Service Cross" => "images/medals/Icon-medal-us-004.tc",
        "Legion of Merit" => "images/medals/Icon-medal-us-005.tc",
        _ => "images/medals/Icon-medal-us-006.tc",
    }
}

/// Authentic Pathway to Glory menu backdrop: weathered sepia `Bg.tc` parchment + faction flag (`Bg-us.tc`/`Bg-german.tc`) + optional HD art!
fn draw_ptg_menu_backdrop(
    pak: &PakArchive,
    assets: &mut RenderAssets,
    faction_flag_tc: Option<&str>,
    blend_hd_title: bool,
) {
    let sw = screen_width();
    let sh = screen_height();
    clear_background(Color::new(0.07, 0.06, 0.05, 1.0));

    if let Some(sepia_bg) = assets.get_ui_hd(pak, "images/menu/Bg.tc") {
        draw_texture_cover(&sepia_bg, 0.0, 0.0, sw, sh, Color::new(0.88, 0.84, 0.76, 1.0));
    }
    if blend_hd_title {
        if let Some(bg) = assets.get_hd_png("title_bg.png") {
            draw_texture_cover(&bg, 0.0, 0.0, sw, sh, Color::new(0.85, 0.80, 0.70, 0.42));
        }
    }
    if let Some(ftc) = faction_flag_tc {
        if let Some(ftex) = assets.get_ui_hd(pak, ftc) {
            let fh = sh * 0.88;
            let fw = fh * (ftex.width() / ftex.height().max(1.0));
            draw_texture_ex(
                &ftex,
                sw - fw * 0.92,
                0.0,
                Color::new(1.0, 1.0, 1.0, 0.42),
                DrawTextureParams {
                    dest_size: Some(vec2(fw, fh)),
                    ..Default::default()
                },
            );
        }
    }
    // Warm military dark editorial glaze for effortless readability
    draw_rectangle(0.0, 0.0, sw, sh, Color::new(0.05, 0.05, 0.04, 0.48));
    // Crisp HD grunge detail + vignette + film grain over the soft low-res originals.
    skin::backdrop_overlay(sw, sh);
}

/// Authentic weathered metallic divider (`images/menu/Horizontal-line-01.tc`)
fn draw_ptg_divider(_pak: &PakArchive, _assets: &mut RenderAssets, x: f32, y: f32, w: f32) {
    skin::divider(x, y, w);
}

/// Authentic torn olive-khaki metallic header banner (`images/menu/Header2.tc`)!
fn draw_ptg_header(
    pak: &PakArchive,
    assets: &mut RenderAssets,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    title: &str,
) {
    let _ = pak;
    skin::concrete_plate(Shape::Torn, x, y, w, h, Color::new(0.80, 0.77, 0.68, 1.0), true);
    // Stencilled brass rank-bar accent on the left of the banner
    draw_rectangle(x + 8.0, y + h * 0.22, 4.0, h * 0.50, Color::new(0.20, 0.15, 0.06, 0.9));
    draw_rectangle(x + 8.0, y + h * 0.22, 3.0, h * 0.50 - 1.0, COL_GOLD);
    // Crisp dark shadow + warm cream stencil text on torn metal header
    draw_text_fit(assets, title, x + 21.0, y + h * 0.65 + 1.5, w - 42.0, 24, 15, true, Color::new(0.05, 0.05, 0.04, 0.85));
    draw_text_fit(assets, title, x + 20.0, y + h * 0.65, w - 42.0, 24, 15, true, Color::new(0.98, 0.95, 0.84, 1.0));
}

/// Authentic Pathway to Glory angled khaki-steel menu item button (`images/menu/2line-over-badge.tc` / `2line-Select-badge.tc`)!
/// Selected or hovered items turn into the iconic bright khaki dogtag tab with crisp dark stencil text!
fn ptg_menu_button(
    pak: &PakArchive,
    assets: &mut RenderAssets,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    label: &str,
    active: bool,
    danger: bool,
    align_left: bool,
) -> bool {
    let (mx, my) = mouse_position();
    let hov = !ui_hover_suppressed() && mx >= x && mx <= x + w && my >= y && my <= y + h;
    let lit = active || hov;
    let tint = if danger {
        if lit {
            Color::new(0.96, 0.42, 0.34, 0.98)
        } else {
            Color::new(0.60, 0.26, 0.22, 0.96)
        }
    } else if active {
        Color::new(1.0, 0.92, 0.70, 1.0)
    } else if hov {
        Color::new(0.90, 0.88, 0.80, 0.98)
    } else {
        Color::new(0.44, 0.42, 0.35, 0.96)
    };
    let _ = pak;
    skin::concrete_plate(if lit { Shape::Tab } else { Shape::Rect }, x, y, w, h, tint, true);
    if active && !danger {
        // Gold selection marker on the left edge
        draw_rectangle(x + 4.0, y + 5.0, 4.0, h - 10.0, Color::new(0.25, 0.18, 0.05, 0.85));
        draw_rectangle(x + 4.0, y + 5.0, 3.0, h - 11.0, Color::new(0.62, 0.44, 0.10, 1.0));
    }
    let text_col = if lit && !danger {
        COL_DARK_INK
    } else {
        COL_TEXT
    };
    let ideal = if h >= 44.0 { 18 } else if h >= 32.0 { 15 } else { 13 };
    let shadow_col = if lit && !danger {
        Color::new(1.0, 0.96, 0.84, 0.40)
    } else {
        Color::new(0.03, 0.03, 0.02, 0.88)
    };
    if align_left {
        let cy = y + h * 0.5 + (ideal as f32) * 0.32;
        draw_text_fit(assets, label, x + 17.0, cy + 1.0, w - 34.0, ideal, 10, true, shadow_col);
        draw_text_fit(assets, label, x + 16.0, cy, w - 34.0, ideal, 10, true, text_col);
    } else {
        draw_text_centered_fit(assets, label, x + 7.0, y + 1.0, w - 12.0, h, ideal, 10, true, shadow_col);
        draw_text_centered_fit(assets, label, x + 6.0, y, w - 12.0, h, ideal, 10, true, text_col);
    }
    hov && is_mouse_button_pressed(MouseButton::Left)
}

/// Authentic N-Gage bottom soft-key plate (`L-soft-badge.tc` left / `R-soft-badge.tc` right)!
fn ptg_soft_key_button(
    pak: &PakArchive,
    assets: &mut RenderAssets,
    is_left: bool,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    label: &str,
    highlight: bool,
) -> bool {
    let (mx, my) = mouse_position();
    let hov = !ui_hover_suppressed() && mx >= x && mx <= x + w && my >= y && my <= y + h;
    let tint = if highlight || hov {
        Color::new(1.0, 0.93, 0.74, 1.0)
    } else {
        Color::new(0.78, 0.75, 0.66, 0.98)
    };
    let _ = pak;
    skin::concrete_plate(if is_left { Shape::SoftLeft } else { Shape::SoftRight }, x, y, w, h, tint, true);
    draw_text_centered_fit(assets, label, x + 15.0, y + 1.0, w - 28.0, h, 16, 11, true, Color::new(1.0, 0.96, 0.84, 0.40));
    draw_text_centered_fit(assets, label, x + 14.0, y, w - 28.0, h, 16, 11, true, COL_DARK_INK);
    hov && is_mouse_button_pressed(MouseButton::Left)
}

pub enum MenuAction {
    None,
    OpenCampaign,
    OpenSkirmish,
    StartCampaignMission(usize),
    StartSkirmish {
        map_idx: usize,
        hotseat: bool,
        player_faction: Faction,
    },
    BackToTitle,
    OpenLanguageSelect,
    WatchIntro,
    WatchCredits,
    OpenHelp,
    SelectLanguage(GameLanguage),
    SelectSquadNation(String),
    CyclePlatoonTag(i8),
    CycleSoldierBranch(usize),
    ConfirmStartIntro,
    ConfirmSkipIntro,
    ToggleFilter,
    ToggleMute,
    Quit,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PauseAction {
    None,
    Resume,
    OpenBigMap,
    OpenHelp,
    ToggleFilter,
    ToggleMute,
    QuitToHq,
}

/// Clean localized UI strings for all 6 official `data.pak` languages!
pub fn loc(lang: GameLanguage, key: &'static str) -> &'static str {
    match (lang, key) {
        // Portuguese
        (GameLanguage::Portuguese, "lang_title") => "SELECIONAR IDIOMA E VOZES DO ESQUADRÃO",
        (GameLanguage::Portuguese, "lang_sub") => "6 idiomas oficiais do jogo original  •  Vozes autênticas por nacionalidade",
        (GameLanguage::Portuguese, "choose_lang") => "1. IDIOMA DO JOGO (TEXTOS, BRIEFINGS E TUTORIAIS)",
        (GameLanguage::Portuguese, "choose_voice") => "2. NACIONALIDADE E VOZES DO TEU ESQUADRÃO ALIADO",
        (GameLanguage::Portuguese, "voice_note") => "Nota: Na 1.ª missão (Pantelleria) os inimigos são italianos e falam italiano; o teu esquadrão usa a voz acima.",
        (GameLanguage::Portuguese, "start_intro") => "VER INTRO E CONTINUAR  >>",
        (GameLanguage::Portuguese, "skip_intro") => "SALTAR INTRO  ->  MENU",
        (GameLanguage::Portuguese, "campaign_btn") => "CAMPANHA SOLO (14 MISSÕES)",
        (GameLanguage::Portuguese, "skirmish_btn") => "ESCARAMUÇA / 2P HOTSEAT (12 MAPAS)",
        (GameLanguage::Portuguese, "watch_intro_btn") => "VER VÍDEO DE INTRO ORIGINAL",
        (GameLanguage::Portuguese, "lang_voice_btn") => "IDIOMA E VOZES",
        (GameLanguage::Portuguese, "exit_btn") => "SAIR PARA O WINDOWS",
        (GameLanguage::Portuguese, "back_menu") => "VOLTAR AO MENU",
        (GameLanguage::Portuguese, "deploy_btn") => "DESTACAR ESQUADRÃO  >>",
        (GameLanguage::Portuguese, "end_turn") => "TERMINAR TURNO",
        (GameLanguage::Portuguese, "battle_map") => "MAPA TÁTICO [B]",
        (GameLanguage::Portuguese, "hud_move") => "MOVER [M]",
        (GameLanguage::Portuguese, "hud_fire") => "DISPARAR [F]",
        (GameLanguage::Portuguese, "hud_watch") => "VIGIAR [L]",
        (GameLanguage::Portuguese, "hud_aim") => "MIRA +AP [Q]",
        (GameLanguage::Portuguese, "hud_reload") => "RECARREGAR [R]",
        (GameLanguage::Portuguese, "hud_stand") => "[Z] DE PÉ",
        (GameLanguage::Portuguese, "hud_kneel") => "[X] AGACH.",
        (GameLanguage::Portuguese, "hud_prone") => "[C] DEIT.",
        (GameLanguage::Portuguese, "hud_mount") => "[E] MONTAR",
        (GameLanguage::Portuguese, "hud_exit_veh") => "SAIR DO VEÍCULO [E]",
        (GameLanguage::Portuguese, "platoon_tag_lbl") => "INSÍGNIA DO PELOTÃO",
        (GameLanguage::Portuguese, "camp_hdr") => "CAMPANHA ALIADA  —  TEATRO EUROPEU 1943–1945",
        (GameLanguage::Portuguese, "skirm_hdr") => "ESCARAMUÇA E 2 JOGADORES HOTSEAT  —  12 MAPAS CLÁSSICOS",
        (GameLanguage::Portuguese, "start_battle") => "INICIAR BATALHA  >>",
        (GameLanguage::Portuguese, "credits_btn") => "CRÉDITOS ORIGINAIS",
        (GameLanguage::Portuguese, "help_btn") => "AJUDA E CONTROLOS",
        (GameLanguage::Portuguese, "vs_ai") => "VS IA TÁTICA",
        (GameLanguage::Portuguese, "hotseat_2p") => "2 JOGADORES HOTSEAT",
        (GameLanguage::Portuguese, "play_allies") => "JOGAR ALIADOS",
        (GameLanguage::Portuguese, "play_axis") => "JOGAR EIXO",
        (GameLanguage::Portuguese, "pause_hdr") => "BATALHA EM PAUSA  —  MENU DE CAMPO",
        (GameLanguage::Portuguese, "pause_resume") => "RETOMAR BATALHA  [ESC]",
        (GameLanguage::Portuguese, "pause_quit") => "SAIR PARA O QUARTEL-GENERAL",
        (GameLanguage::Portuguese, "pause_confirm") => "CONFIRMAR SAÍDA? (CLICA DE NOVO)",
        (GameLanguage::Portuguese, "pause_confirm_campaign") => "ABANDONAR = DERROTA (CLICA DE NOVO)",
        (GameLanguage::Portuguese, "victory_hdr") => "MISSÃO CUMPRIDA!",
        (GameLanguage::Portuguese, "defeat_hdr") => "MISSÃO FALHADA — ESQUADRÃO PERDIDO",
        (GameLanguage::Portuguese, "next_mission") => "PRÓXIMA MISSÃO  >>",
        (GameLanguage::Portuguese, "watch_ending") => "VER FINAL DA CAMPANHA  >>",
        (GameLanguage::Portuguese, "return_hq") => "VOLTAR AO HQ",
        (GameLanguage::Portuguese, "survived") => "SOBREVIVEU",
        (GameLanguage::Portuguese, "fire_confirm") => "DISPARAR [ENTER]",
        (GameLanguage::Portuguese, "cancel") => "CANCELAR",
        (GameLanguage::Portuguese, "ground_target") => "ALVO NO SOLO",
        (GameLanguage::Portuguese, "blocked_oor") => "BLOQUEADO / FORA DE ALCANCE",
        (GameLanguage::Portuguese, "impassable") => "TERRENO INTRANSITÁVEL",
        (GameLanguage::Portuguese, "set_watch") => "DEFINIR DIREÇÃO DE VIGIA (-1 AP)",
        (GameLanguage::Portuguese, "need_1ap") => "PRECISA DE 1 AP PARA RODAR",
        (GameLanguage::Portuguese, "click_lock") => "[CLICA P/ FIXAR ALVO]",
        (GameLanguage::Portuguese, "enemy_ow") => "! VIGIA INIMIGA !",
        (GameLanguage::Portuguese, "exposed") => "EXPOSTO",
        (GameLanguage::Portuguese, "close_btn") => "FECHAR [ESC]",
        (GameLanguage::Portuguese, "map_hdr") => "MAPA TÁTICO DE OPERAÇÕES (CLICA PARA FOCAR)",
        (GameLanguage::Portuguese, "map_legend") => "AZUL: Teu Esquadrão • AMARELO: Aliados NPC • VERMELHO: Eixo • CINZA: Vazio • DOURADO: Objetivo",
        (GameLanguage::Portuguese, "click_branch") => "Clica na insígnia do soldado para mudar de especialidade • Clica no emblema para mudar",
        (GameLanguage::Portuguese, "select_op") => "SELECIONAR OPERAÇÃO (14 MISSÕES)",
        (GameLanguage::Portuguese, "intel_brief") => "RELATÓRIO DE INTELIGÊNCIA",
        (GameLanguage::Portuguese, "squad_assigned") => "ESQUADRÃO DESTACADO PARA ESTA OPERAÇÃO",
        (GameLanguage::Portuguese, "pause_btn") => "PAUSA [ESC]",
        // Spanish
        (GameLanguage::Spanish, "lang_title") => "SELECCIONAR IDIOMA Y VOCES DEL ESCUADRÓN",
        (GameLanguage::Spanish, "lang_sub") => "6 idiomas oficiales del juego original  •  Voces auténticas por nacionalidad",
        (GameLanguage::Spanish, "choose_lang") => "1. IDIOMA DEL JUEGO (TEXTOS, INFORMES Y TUTORIALES)",
        (GameLanguage::Spanish, "choose_voice") => "2. NACIONALIDAD Y VOCES DE TU ESCUADRÓN ALIADO",
        (GameLanguage::Spanish, "voice_note") => "Nota: En la 1.ª misión (Pantelleria) los enemigos son italianos; tu escuadrón usa la voz elegida arriba.",
        (GameLanguage::Spanish, "start_intro") => "VER INTRO Y CONTINUAR  >>",
        (GameLanguage::Spanish, "skip_intro") => "SALTAR INTRO  ->  MENÚ",
        (GameLanguage::Spanish, "campaign_btn") => "CAMPAÑA INDIVIDUAL (14 MISIONES)",
        (GameLanguage::Spanish, "skirmish_btn") => "ESCARAMUZA / 2P HOTSEAT (12 MAPAS)",
        (GameLanguage::Spanish, "watch_intro_btn") => "VER INTRO ORIGINAL",
        (GameLanguage::Spanish, "lang_voice_btn") => "IDIOMA Y VOCES",
        (GameLanguage::Spanish, "exit_btn") => "SALIR A WINDOWS",
        (GameLanguage::Spanish, "back_menu") => "VOLVER AL MENÚ",
        (GameLanguage::Spanish, "deploy_btn") => "DESPLEGAR ESCUADRÓN  >>",
        (GameLanguage::Spanish, "end_turn") => "FIN DE TURNO",
        (GameLanguage::Spanish, "battle_map") => "MAPA TÁCTICO [B]",
        (GameLanguage::Spanish, "hud_move") => "MOVER [M]",
        (GameLanguage::Spanish, "hud_fire") => "DISPARAR [F]",
        (GameLanguage::Spanish, "hud_watch") => "VIGILAR [L]",
        (GameLanguage::Spanish, "hud_aim") => "APUNTAR [Q]",
        (GameLanguage::Spanish, "hud_reload") => "RECARGAR [R]",
        (GameLanguage::Spanish, "hud_stand") => "[Z] DE PIE",
        (GameLanguage::Spanish, "hud_kneel") => "[X] AGACH.",
        (GameLanguage::Spanish, "hud_prone") => "[C] TEND.",
        (GameLanguage::Spanish, "hud_mount") => "[E] SUBIR",
        (GameLanguage::Spanish, "hud_exit_veh") => "SALIR DEL VEHÍCULO [E]",
        (GameLanguage::Spanish, "platoon_tag_lbl") => "EMBLEMA DEL PELOTÓN",
        (GameLanguage::Spanish, "camp_hdr") => "CAMPAÑA ALIADA  —  TEATRO EUROPEO 1943–1945",
        (GameLanguage::Spanish, "skirm_hdr") => "ESCARAMUZA Y 2J HOTSEAT  —  12 MAPAS CLÁSICOS",
        (GameLanguage::Spanish, "start_battle") => "COMENZAR BATALLA  >>",
        (GameLanguage::Spanish, "credits_btn") => "CRÉDITOS ORIGINALES",
        (GameLanguage::Spanish, "help_btn") => "AYUDA Y CONTROLES",
        (GameLanguage::Spanish, "vs_ai") => "VS IA TÁCTICA",
        (GameLanguage::Spanish, "hotseat_2p") => "2 JUGADORES HOTSEAT",
        (GameLanguage::Spanish, "play_allies") => "JUGAR ALIADOS",
        (GameLanguage::Spanish, "play_axis") => "JUGAR EJE",
        (GameLanguage::Spanish, "pause_hdr") => "BATALLA EN PAUSA  —  MENÚ DE CAMPO",
        (GameLanguage::Spanish, "pause_resume") => "REANUDAR BATALLA  [ESC]",
        (GameLanguage::Spanish, "pause_quit") => "SALIR AL CUARTEL GENERAL",
        (GameLanguage::Spanish, "pause_confirm") => "¿CONFIRMAR SALIDA? (PULSA OTRA VEZ)",
        (GameLanguage::Spanish, "pause_confirm_campaign") => "ABANDONAR = DERROTA (PULSA OTRA VEZ)",
        (GameLanguage::Spanish, "victory_hdr") => "¡MISIÓN CUMPLIDA!",
        (GameLanguage::Spanish, "defeat_hdr") => "MISIÓN FALLIDA — ESCUADRÓN PERDIDO",
        (GameLanguage::Spanish, "next_mission") => "SIGUIENTE MISIÓN  >>",
        (GameLanguage::Spanish, "watch_ending") => "VER FINAL DE CAMPAÑA  >>",
        (GameLanguage::Spanish, "return_hq") => "VOLVER AL CG",
        (GameLanguage::Spanish, "survived") => "SOBREVIVIÓ",
        (GameLanguage::Spanish, "fire_confirm") => "DISPARAR [ENTER]",
        (GameLanguage::Spanish, "cancel") => "CANCELAR",
        (GameLanguage::Spanish, "ground_target") => "OBJETIVO EN SUELO",
        (GameLanguage::Spanish, "blocked_oor") => "BLOQUEADO / FUERA DE ALCANCE",
        (GameLanguage::Spanish, "impassable") => "TERRENO INTRANSITABLE",
        (GameLanguage::Spanish, "set_watch") => "FIJAR DIRECCIÓN DE VIGILANCIA (-1 AP)",
        (GameLanguage::Spanish, "need_1ap") => "NECESITAS 1 AP PARA GIRAR",
        (GameLanguage::Spanish, "click_lock") => "[CLIC P/ FIJAR]",
        (GameLanguage::Spanish, "enemy_ow") => "! VIGILANCIA ENEMIGA !",
        (GameLanguage::Spanish, "exposed") => "EXPUESTO",
        (GameLanguage::Spanish, "close_btn") => "CERRAR [ESC]",
        (GameLanguage::Spanish, "map_hdr") => "MAPA TÁCTICO (CLIC PARA ENFOCAR CÁMARA)",
        (GameLanguage::Spanish, "map_legend") => "AZUL: Tu Escuadrón • AMARILLO: Aliados NPC • ROJO: Eje • GRIS: Vacío • ORO: Objetivo",
        (GameLanguage::Spanish, "click_branch") => "Clic en la insignia para cambiar rama • Clic en el emblema para cambiar",
        (GameLanguage::Spanish, "select_op") => "SELECCIONAR OPERACIÓN (14 MISIONES)",
        (GameLanguage::Spanish, "intel_brief") => "INFORME DE INTELIGENCIA",
        (GameLanguage::Spanish, "squad_assigned") => "ESCUADRÓN ASIGNADO A ESTA OPERACIÓN",
        (GameLanguage::Spanish, "pause_btn") => "PAUSA [ESC]",
        // French
        (GameLanguage::French, "lang_title") => "LANGUE DU JEU ET VOIX DE L'ESCOUADE",
        (GameLanguage::French, "lang_sub") => "6 langues officielles du jeu original  •  Voix authentiques par nationalité",
        (GameLanguage::French, "choose_lang") => "1. LANGUE DU JEU (TEXTES, BRIEFINGS ET DIDACTICIELS)",
        (GameLanguage::French, "choose_voice") => "2. NATIONALITÉ ET VOIX DE VOTRE ESCOUADE ALLIÉE",
        (GameLanguage::French, "voice_note") => "Note : Dans la mission 1 (Pantelleria), les ennemis sont italiens ; votre escouade parle la langue ci-dessus.",
        (GameLanguage::French, "start_intro") => "VOIR L'INTRO ET CONTINUER  >>",
        (GameLanguage::French, "skip_intro") => "PASSER L'INTRO  ->  MENU",
        (GameLanguage::French, "campaign_btn") => "CAMPAGNE SOLO (14 MISSIONS)",
        (GameLanguage::French, "skirmish_btn") => "ESCARMOUCHE / 2J HOTSEAT (12 CARTES)",
        (GameLanguage::French, "watch_intro_btn") => "VOIR L'INTRO ORIGINALE",
        (GameLanguage::French, "lang_voice_btn") => "LANGUE ET VOIX",
        (GameLanguage::French, "exit_btn") => "QUITTER VERS WINDOWS",
        (GameLanguage::French, "back_menu") => "RETOUR AU MENU",
        (GameLanguage::French, "deploy_btn") => "DÉPLOYER L'ESCOUADE  >>",
        (GameLanguage::French, "end_turn") => "FIN DU TOUR",
        (GameLanguage::French, "battle_map") => "CARTE TACTIQUE [B]",
        (GameLanguage::French, "hud_move") => "BOUGER [M]",
        (GameLanguage::French, "hud_fire") => "TIRER [F]",
        (GameLanguage::French, "hud_watch") => "VEILLER [L]",
        (GameLanguage::French, "hud_aim") => "VISER [Q]",
        (GameLanguage::French, "hud_reload") => "RECHARGER [R]",
        (GameLanguage::French, "hud_stand") => "[Z] DEBOUT",
        (GameLanguage::French, "hud_kneel") => "[X] ACCR.",
        (GameLanguage::French, "hud_prone") => "[C] COUCH.",
        (GameLanguage::French, "hud_mount") => "[E] MONTER",
        (GameLanguage::French, "hud_exit_veh") => "SORTIR DU VÉHICULE [E]",
        (GameLanguage::French, "platoon_tag_lbl") => "INSIGNE DE SECTION",
        (GameLanguage::French, "camp_hdr") => "CAMPAGNE ALLIÉE  —  THÉÂTRE EUROPÉEN 1943–1945",
        (GameLanguage::French, "skirm_hdr") => "ESCARMOUCHE ET 2J HOTSEAT  —  12 CARTES CLASSIQUES",
        (GameLanguage::French, "start_battle") => "LANCER LA BATAILLE  >>",
        (GameLanguage::French, "credits_btn") => "CRÉDITS ORIGINAUX",
        (GameLanguage::French, "help_btn") => "AIDE ET COMMANDES",
        (GameLanguage::French, "vs_ai") => "VS IA TACTIQUE",
        (GameLanguage::French, "hotseat_2p") => "2 JOUEURS HOTSEAT",
        (GameLanguage::French, "play_allies") => "JOUER ALLIÉS",
        (GameLanguage::French, "play_axis") => "JOUER AXE",
        (GameLanguage::French, "pause_hdr") => "BATAILLE EN PAUSE  —  MENU TACTIQUE",
        (GameLanguage::French, "pause_resume") => "REPRENDRE LA BATAILLE  [ESC]",
        (GameLanguage::French, "pause_quit") => "QUITTER VERS LE QG",
        (GameLanguage::French, "pause_confirm") => "CONFIRMER ? (CLIQUEZ ENCORE)",
        (GameLanguage::French, "pause_confirm_campaign") => "ABANDON = DÉFAITE (CLIQUEZ ENCORE)",
        (GameLanguage::French, "victory_hdr") => "MISSION ACCOMPLIE !",
        (GameLanguage::French, "defeat_hdr") => "MISSION ÉCHOUÉE — ESCOUADE PERDUE",
        (GameLanguage::French, "next_mission") => "MISSION SUIVANTE  >>",
        (GameLanguage::French, "watch_ending") => "VOIR FIN DE CAMPAGNE  >>",
        (GameLanguage::French, "return_hq") => "RETOUR AU QG",
        (GameLanguage::French, "survived") => "SURVÉCU",
        (GameLanguage::French, "fire_confirm") => "TIRER [ENTER]",
        (GameLanguage::French, "cancel") => "ANNULER",
        (GameLanguage::French, "ground_target") => "CIBLE AU SOL",
        (GameLanguage::French, "blocked_oor") => "BLOQUÉ / HORS DE PORTÉE",
        (GameLanguage::French, "impassable") => "TERRAIN IMPRATICABLE",
        (GameLanguage::French, "set_watch") => "ORIENTER LA VEILLE (-1 AP)",
        (GameLanguage::French, "need_1ap") => "1 AP REQUIS POUR PIVOTER",
        (GameLanguage::French, "click_lock") => "[CLIC P/ VERROUILLER]",
        (GameLanguage::French, "enemy_ow") => "! VEILLE ENNEMIE !",
        (GameLanguage::French, "exposed") => "EXPOSÉ",
        (GameLanguage::French, "close_btn") => "FERMER [ESC]",
        (GameLanguage::French, "map_hdr") => "CARTE TACTIQUE (CLIC POUR CENTRER)",
        (GameLanguage::French, "map_legend") => "BLEU: Votre Escouade • JAUNE: Alliés PNJ • ROUGE: Axe • GRIS: Vide • OR: Objectif",
        (GameLanguage::French, "click_branch") => "Clic sur l'insigne pour changer de rôle • Clic sur l'emblème pour changer",
        (GameLanguage::French, "select_op") => "CHOISIR L'OPÉRATION (14 MISSIONS)",
        (GameLanguage::French, "intel_brief") => "RAPPORT DE RENSEIGNEMENT",
        (GameLanguage::French, "squad_assigned") => "ESCOUADE ASSIGNÉE À CETTE OPÉRATION",
        (GameLanguage::French, "pause_btn") => "PAUSE [ESC]",
        // German
        (GameLanguage::German, "lang_title") => "SPRACHE & TRUPPSTIMMEN WÄHLEN",
        (GameLanguage::German, "lang_sub") => "6 offizielle Spielsprachen  •  Authentische Stimmen nach Nationalität",
        (GameLanguage::German, "choose_lang") => "1. SPIELSPRACHE (TEXTE, BRIEFINGS & TUTORIALS)",
        (GameLanguage::German, "choose_voice") => "2. NATIONALITÄT & STIMMEN DEINES ALLIIERTEN TRUPPS",
        (GameLanguage::German, "voice_note") => "Hinweis: In Mission 1 (Pantelleria) sind die Feinde Italiener; dein Trupp nutzt die gewählte Stimme oben.",
        (GameLanguage::German, "start_intro") => "INTRO ANSEHEN & WEITER  >>",
        (GameLanguage::German, "skip_intro") => "INTRO ÜBERSPRINGEN  ->  MENÜ",
        (GameLanguage::German, "campaign_btn") => "EINZELSPIELER-KAMPAGNE (14 MISSIONEN)",
        (GameLanguage::German, "skirmish_btn") => "GEFECHT / 2P HOTSEAT (12 KARTEN)",
        (GameLanguage::German, "watch_intro_btn") => "ORIGINAL-INTRO ANSEHEN",
        (GameLanguage::German, "lang_voice_btn") => "SPRACHE & STIMMEN",
        (GameLanguage::German, "exit_btn") => "BEENDEN",
        (GameLanguage::German, "back_menu") => "ZURÜCK ZUM MENÜ",
        (GameLanguage::German, "deploy_btn") => "TRUPP EINSETZEN  >>",
        (GameLanguage::German, "end_turn") => "ZUG BEENDEN",
        (GameLanguage::German, "battle_map") => "ÜBERSICHTSKARTE [B]",
        (GameLanguage::German, "hud_move") => "BEWEGEN [M]",
        (GameLanguage::German, "hud_fire") => "FEUERN [F]",
        (GameLanguage::German, "hud_watch") => "SICHERN [L]",
        (GameLanguage::German, "hud_aim") => "ZIELEN [Q]",
        (GameLanguage::German, "hud_reload") => "NACHLADEN [R]",
        (GameLanguage::German, "hud_stand") => "[Z] STEHEN",
        (GameLanguage::German, "hud_kneel") => "[X] KNIEN",
        (GameLanguage::German, "hud_prone") => "[C] LIEGEN",
        (GameLanguage::German, "hud_mount") => "[E] EINST.",
        (GameLanguage::German, "hud_exit_veh") => "FAHRZEUG VERLASSEN [E]",
        (GameLanguage::German, "platoon_tag_lbl") => "ZUGABZEICHEN",
        (GameLanguage::German, "camp_hdr") => "ALLIIERTE KAMPAGNE  —  EUROPA 1943–1945",
        (GameLanguage::German, "skirm_hdr") => "GEFECHT & 2P HOTSEAT  —  12 KLASSISCHE KARTEN",
        (GameLanguage::German, "start_battle") => "SCHLACHT STARTEN  >>",
        (GameLanguage::German, "credits_btn") => "ORIGINAL-CREDITS",
        (GameLanguage::German, "help_btn") => "HILFE & STEUERUNG",
        (GameLanguage::German, "vs_ai") => "GEGEN TAKTIK-KI",
        (GameLanguage::German, "hotseat_2p") => "2-SPIELER HOTSEAT",
        (GameLanguage::German, "play_allies") => "ALLIIERTE",
        (GameLanguage::German, "play_axis") => "ACHSENMÄCHTE",
        (GameLanguage::German, "pause_hdr") => "GEFECHT PAUSIERT  —  FELDMENÜ",
        (GameLanguage::German, "pause_resume") => "GEFECHT FORTSETZEN  [ESC]",
        (GameLanguage::German, "pause_quit") => "ZURÜCK ZUM HQ",
        (GameLanguage::German, "pause_confirm") => "WIRKLICH BEENDEN? (ERNEUT KLICKEN)",
        (GameLanguage::German, "pause_confirm_campaign") => "ABBRUCH = NIEDERLAGE (ERNEUT KLICKEN)",
        (GameLanguage::German, "victory_hdr") => "MISSION ERFÜLLT!",
        (GameLanguage::German, "defeat_hdr") => "MISSION GESCHEITERT",
        (GameLanguage::German, "next_mission") => "NÄCHSTE MISSION  >>",
        (GameLanguage::German, "watch_ending") => "KAMPAGNEN-FINALE  >>",
        (GameLanguage::German, "return_hq") => "ZURÜCK ZUM HQ",
        (GameLanguage::German, "survived") => "ÜBERLEBT",
        (GameLanguage::German, "fire_confirm") => "FEUERN [ENTER]",
        (GameLanguage::German, "cancel") => "ABBRECHEN",
        (GameLanguage::German, "ground_target") => "BODENZIEL",
        (GameLanguage::German, "blocked_oor") => "BLOCKIERT / AUSSER REICHWEITE",
        (GameLanguage::German, "impassable") => "UNPASSIERBARES GELÄNDE",
        (GameLanguage::German, "set_watch") => "SICHERUNGSRICHTUNG (-1 AP)",
        (GameLanguage::German, "need_1ap") => "1 AP ZUM DREHEN NÖTIG",
        (GameLanguage::German, "click_lock") => "[KLICK ZUM ANVISIEREN]",
        (GameLanguage::German, "enemy_ow") => "! FEINDLICHE SICHERUNG !",
        (GameLanguage::German, "exposed") => "UNGEDECKT",
        (GameLanguage::German, "close_btn") => "SCHLIESSEN [ESC]",
        (GameLanguage::German, "map_hdr") => "TAKTISCHE KARTE (KLICKEN ZUM ZENTRIEREN)",
        (GameLanguage::German, "map_legend") => "BLAU: Eigener Trupp • GELB: Verbündete • ROT: Feind • GRAU: Leer • GOLD: Ziel",
        (GameLanguage::German, "click_branch") => "Abzeichen klicken für Truppengattung • Emblem klicken zum Wechseln",
        (GameLanguage::German, "select_op") => "OPERATION WÄHLEN (14 MISSIONEN)",
        (GameLanguage::German, "intel_brief") => "EINSATZBESPRECHUNG",
        (GameLanguage::German, "squad_assigned") => "EINGETEILTER TRUPP",
        (GameLanguage::German, "pause_btn") => "PAUSE [ESC]",
        // Italian
        (GameLanguage::Italian, "lang_title") => "SELEZIONA LINGUA E VOCI DELLA SQUADRA",
        (GameLanguage::Italian, "lang_sub") => "6 lingue ufficiali originali  •  Voci autentiche per nazionalità",
        (GameLanguage::Italian, "choose_lang") => "1. LINGUA DEL GIOCO (TESTI, BRIEFING E TUTORIAL)",
        (GameLanguage::Italian, "choose_voice") => "2. NAZIONALITÀ E VOCI DELLA TUA SQUADRA ALLEATA",
        (GameLanguage::Italian, "voice_note") => "Nota: Nella missione 1 (Pantelleria) i nemici sono italiani; la tua squadra usa la voce selezionata sopra.",
        (GameLanguage::Italian, "start_intro") => "GUARDA INTRO E CONTINUA  >>",
        (GameLanguage::Italian, "skip_intro") => "SALTA INTRO  ->  MENU",
        (GameLanguage::Italian, "campaign_btn") => "CAMPAGNA SINGOLA (14 MISSIONI)",
        (GameLanguage::Italian, "skirmish_btn") => "SCHERMAGLIA / 2P HOTSEAT (12 MAPPE)",
        (GameLanguage::Italian, "watch_intro_btn") => "GUARDA INTRO ORIGINALE",
        (GameLanguage::Italian, "lang_voice_btn") => "LINGUA E VOCI",
        (GameLanguage::Italian, "exit_btn") => "ESCI A WINDOWS",
        (GameLanguage::Italian, "back_menu") => "TORNA AL MENU",
        (GameLanguage::Italian, "deploy_btn") => "SCHIERA SQUADRA  >>",
        (GameLanguage::Italian, "end_turn") => "FINE TURNO",
        (GameLanguage::Italian, "battle_map") => "MAPPA MISSIONE [B]",
        (GameLanguage::Italian, "hud_move") => "MUOVI [M]",
        (GameLanguage::Italian, "hud_fire") => "SPARA [F]",
        (GameLanguage::Italian, "hud_watch") => "SORVEGLIA [L]",
        (GameLanguage::Italian, "hud_aim") => "MIRA +AP [Q]",
        (GameLanguage::Italian, "hud_reload") => "RICARICA [R]",
        (GameLanguage::Italian, "hud_stand") => "[Z] IN PIEDI",
        (GameLanguage::Italian, "hud_kneel") => "[X] INGIN.",
        (GameLanguage::Italian, "hud_prone") => "[C] SDRAI.",
        (GameLanguage::Italian, "hud_mount") => "[E] SALI",
        (GameLanguage::Italian, "hud_exit_veh") => "ESCI DAL VEICOLO [E]",
        (GameLanguage::Italian, "platoon_tag_lbl") => "STEMMA PLOTONE",
        (GameLanguage::Italian, "camp_hdr") => "CAMPAGNA ALLEATA  —  TEATRO EUROPEO 1943–1945",
        (GameLanguage::Italian, "skirm_hdr") => "SCHERMAGLIA E 2P HOTSEAT  —  12 MAPPE CLASSICHE",
        (GameLanguage::Italian, "start_battle") => "INIZIA BATTAGLIA  >>",
        (GameLanguage::Italian, "credits_btn") => "RICONOSCIMENTI",
        (GameLanguage::Italian, "help_btn") => "AIUTO E COMANDI",
        (GameLanguage::Italian, "vs_ai") => "VS IA TATTICA",
        (GameLanguage::Italian, "hotseat_2p") => "2 GIOCATORI HOTSEAT",
        (GameLanguage::Italian, "play_allies") => "GIOCA ALLEATI",
        (GameLanguage::Italian, "play_axis") => "GIOCA ASSE",
        (GameLanguage::Italian, "pause_hdr") => "BATTAGLIA IN PAUSA  —  MENU DI CAMPO",
        (GameLanguage::Italian, "pause_resume") => "RIPRENDI BATTAGLIA  [ESC]",
        (GameLanguage::Italian, "pause_quit") => "TORNA AL QUARTIER GENERALE",
        (GameLanguage::Italian, "pause_confirm") => "CONFERMI USCITA? (CLICCA ANCORA)",
        (GameLanguage::Italian, "pause_confirm_campaign") => "ABBANDONO = SCONFITTA (CLICCA ANCORA)",
        (GameLanguage::Italian, "victory_hdr") => "MISSIONE COMPIUTA!",
        (GameLanguage::Italian, "defeat_hdr") => "MISSIONE FALLITA — SQUADRA PERSA",
        (GameLanguage::Italian, "next_mission") => "PROSSIMA MISSIONE  >>",
        (GameLanguage::Italian, "watch_ending") => "GUARDA FINALE CAMPAGNA  >>",
        (GameLanguage::Italian, "return_hq") => "TORNA AL QG",
        (GameLanguage::Italian, "survived") => "SOPRAVVISSUTO",
        (GameLanguage::Italian, "fire_confirm") => "FUOCO [ENTER]",
        (GameLanguage::Italian, "cancel") => "ANNULLA",
        (GameLanguage::Italian, "ground_target") => "BERSAGLIO A TERRA",
        (GameLanguage::Italian, "blocked_oor") => "BLOCCATO / FUORI PORTATA",
        (GameLanguage::Italian, "impassable") => "TERRENO INVALICABILE",
        (GameLanguage::Italian, "set_watch") => "IMPOSTA SORVEGLIANZA (-1 AP)",
        (GameLanguage::Italian, "need_1ap") => "SERVE 1 AP PER RUOTARE",
        (GameLanguage::Italian, "click_lock") => "[CLIC P/ AGGANCIARE]",
        (GameLanguage::Italian, "enemy_ow") => "! SORVEGLIANZA NEMICA !",
        (GameLanguage::Italian, "exposed") => "ESPOSTO",
        (GameLanguage::Italian, "close_btn") => "CHIUDI [ESC]",
        (GameLanguage::Italian, "map_hdr") => "MAPPA TATTICA (CLICCA PER CENTRARE)",
        (GameLanguage::Italian, "map_legend") => "BLU: Tua Squadra • GIALLO: Alleati PNG • ROSSO: Asse • GRIGIO: Vuoto • ORO: Obiettivo",
        (GameLanguage::Italian, "click_branch") => "Clicca l'insegna per cambiare ruolo • Clicca lo stemma per cambiare",
        (GameLanguage::Italian, "select_op") => "SELEZIONA OPERAZIONE (14 MISSIONI)",
        (GameLanguage::Italian, "intel_brief") => "BRIEFING DI INTELLIGENCE",
        (GameLanguage::Italian, "squad_assigned") => "SQUADRA ASSEGNATA ALL'OPERAZIONE",
        (GameLanguage::Italian, "pause_btn") => "PAUSA [ESC]",
        // English default
        (_, "lang_title") => "SELECT LANGUAGE & SQUAD VOICES",
        (_, "lang_sub") => "6 Official Original Game Languages  •  Authentic Nation Voices",
        (_, "choose_lang") => "1. GAME LANGUAGE (MENUS, BRIEFINGS & TUTORIALS)",
        (_, "choose_voice") => "2. ALLIED SQUAD NATIONALITY & VOICE ACCENT",
        (_, "voice_note") => "Note: In Mission 1 (Pantelleria), enemy troops are Italian and speak Italian; your squad uses the voice above.",
        (_, "start_intro") => "WATCH INTRO & CONTINUE  >>",
        (_, "skip_intro") => "SKIP INTRO  ->  MAIN MENU",
        (_, "campaign_btn") => "SINGLEPLAYER CAMPAIGN (14 MISSIONS)",
        (_, "skirmish_btn") => "SKIRMISH / 2P HOTSEAT (12 MAPS)",
        (_, "watch_intro_btn") => "WATCH ORIGINAL INTRO MOVIE",
        (_, "lang_voice_btn") => "LANGUAGE & VOICES",
        (_, "exit_btn") => "EXIT TO WINDOWS",
        (_, "back_menu") => "BACK TO MENU",
        (_, "deploy_btn") => "DEPLOY SQUAD  >>",
        (_, "end_turn") => "END TURN",
        (_, "battle_map") => "BATTLE MAP [B]",
        (_, "hud_move") => "MOVE [M]",
        (_, "hud_fire") => "FIRE [F]",
        (_, "hud_watch") => "WATCH [L]",
        (_, "hud_aim") => "AIM +AP [Q]",
        (_, "hud_reload") => "RELOAD [R]",
        (_, "hud_stand") => "[Z] STAND",
        (_, "hud_kneel") => "[X] KNEEL",
        (_, "hud_prone") => "[C] PRONE",
        (_, "hud_mount") => "[E] MOUNT",
        (_, "hud_exit_veh") => "EXIT VEHICLE [E]",
        (_, "platoon_tag_lbl") => "PLATOON EMBLEM",
        (_, "camp_hdr") => "ALLIED SINGLEPLAYER CAMPAIGN  —  1943–1945 EUROPEAN THEATER",
        (_, "skirm_hdr") => "SKIRMISH & 2-PLAYER HOTSEAT  —  12 CLASSIC BATTLEFIELDS",
        (_, "start_battle") => "LAUNCH BATTLE  >>",
        (_, "credits_btn") => "ORIGINAL CREDITS",
        (_, "help_btn") => "HELP & CONTROLS",
        (_, "vs_ai") => "VS TACTICAL AI",
        (_, "hotseat_2p") => "2-PLAYER HOTSEAT",
        (_, "play_allies") => "PLAY ALLIES",
        (_, "play_axis") => "PLAY AXIS",
        (_, "pause_hdr") => "BATTLE PAUSED  —  FIELD MENU",
        (_, "pause_resume") => "RESUME BATTLE  [ESC]",
        (_, "pause_quit") => "ABORT TO HEADQUARTERS",
        (_, "pause_confirm") => "CONFIRM ABORT? (CLICK AGAIN)",
        (_, "pause_confirm_campaign") => "ABORT = DEFEAT (CLICK AGAIN)",
        (_, "victory_hdr") => "MISSION ACCOMPLISHED!",
        (_, "defeat_hdr") => "MISSION FAILED — SQUAD LOST",
        (_, "next_mission") => "NEXT MISSION  >>",
        (_, "watch_ending") => "WATCH CAMPAIGN ENDING  >>",
        (_, "return_hq") => "RETURN TO HQ",
        (_, "survived") => "SURVIVED",
        (_, "fire_confirm") => "FIRE [ENTER]",
        (_, "cancel") => "CANCEL",
        (_, "ground_target") => "GROUND TARGET",
        (_, "blocked_oor") => "BLOCKED / OUT OF RANGE",
        (_, "impassable") => "IMPASSABLE TERRAIN",
        (_, "set_watch") => "SET OVERWATCH DIRECTION (-1 AP)",
        (_, "need_1ap") => "NEED 1 AP TO TURN",
        (_, "click_lock") => "[CLICK TO LOCK & AIM]",
        (_, "enemy_ow") => "! ENEMY OVERWATCH !",
        (_, "exposed") => "EXPOSED",
        (_, "close_btn") => "CLOSE [ESC]",
        (_, "map_hdr") => "TACTICAL BATTLE MAP (CLICK TO FOCUS CAMERA)",
        (_, "map_legend") => "BLUE: Your Squad • YELLOW: Friendly NPC • RED: Spotted Enemy • GRAY: Empty • GOLD: Objective",
        (_, "click_branch") => "Click any soldier's branch badge to change class • Click Platoon Emblem to switch",
        (_, "select_op") => "SELECT OPERATION (14 MISSIONS)",
        (_, "intel_brief") => "INTELLIGENCE BRIEFING",
        (_, "squad_assigned") => "SQUAD ASSIGNED TO THIS OPERATION",
        (GameLanguage::Portuguese, "resume_btn") => "PRONTO / CONTINUAR",
        (GameLanguage::Spanish, "resume_btn") => "LISTO / CONTINUAR",
        (GameLanguage::French, "resume_btn") => "PRÊT / CONTINUER",
        (GameLanguage::German, "resume_btn") => "BEREIT / WEITER",
        (GameLanguage::Italian, "resume_btn") => "PRONTO / CONTINUA",
        (_, "resume_btn") => "READY / CONTINUE",
        (GameLanguage::Portuguese, "turn_word") => "TURNO",
        (GameLanguage::Spanish, "turn_word") => "TURNO",
        (GameLanguage::French, "turn_word") => "TOUR",
        (GameLanguage::German, "turn_word") => "RUNDE",
        (GameLanguage::Italian, "turn_word") => "TURNO",
        (_, "turn_word") => "TURN",
        (GameLanguage::Portuguese, "allies_word") => "ALIADOS",
        (GameLanguage::Spanish, "allies_word") => "ALIADOS",
        (GameLanguage::French, "allies_word") => "ALLIÉS",
        (GameLanguage::German, "allies_word") => "ALLIIERTE",
        (GameLanguage::Italian, "allies_word") => "ALLEATI",
        (_, "allies_word") => "ALLIES",
        (GameLanguage::Portuguese, "axis_word") => "EIXO",
        (GameLanguage::Spanish, "axis_word") => "EJE",
        (GameLanguage::French, "axis_word") => "AXE",
        (GameLanguage::German, "axis_word") => "ACHSE",
        (GameLanguage::Italian, "axis_word") => "ASSE",
        (_, "axis_word") => "AXIS",
        (GameLanguage::Portuguese, "squad_hdr") => "ESQUADRÃO  [TAB]",
        (GameLanguage::Spanish, "squad_hdr") => "ESCUADRA  [TAB]",
        (GameLanguage::French, "squad_hdr") => "ESCOUADE  [TAB]",
        (GameLanguage::German, "squad_hdr") => "TRUPP  [TAB]",
        (GameLanguage::Italian, "squad_hdr") => "SQUADRA  [TAB]",
        (_, "squad_hdr") => "SQUAD  [TAB]",
        (GameLanguage::Portuguese, "bleeding_tag") => " [A SANGRAR!]",
        (GameLanguage::Spanish, "bleeding_tag") => " [SANGRANDO!]",
        (GameLanguage::French, "bleeding_tag") => " [HÉMORRAGIE!]",
        (GameLanguage::German, "bleeding_tag") => " [BLUTET!]",
        (GameLanguage::Italian, "bleeding_tag") => " [FERITO!]",
        (_, "bleeding_tag") => " [BLEEDING!]",
        (GameLanguage::Portuguese, "pinned_tag") => " [SUPRIMIDO]",
        (GameLanguage::Spanish, "pinned_tag") => " [SUPRIMIDO]",
        (GameLanguage::French, "pinned_tag") => " [CLOUÉ]",
        (GameLanguage::German, "pinned_tag") => " [NIEDERGEHALTEN]",
        (GameLanguage::Italian, "pinned_tag") => " [BLOCCATO]",
        (_, "pinned_tag") => " [PINNED]",
        (GameLanguage::Portuguese, "overwatch_tag") => " [VIGILÂNCIA]",
        (GameLanguage::Spanish, "overwatch_tag") => " [VIGILANCIA]",
        (GameLanguage::French, "overwatch_tag") => " [VIGILANCE]",
        (GameLanguage::German, "overwatch_tag") => " [FEUERBEREIT]",
        (GameLanguage::Italian, "overwatch_tag") => " [COPERTURA]",
        (_, "overwatch_tag") => " [OVERWATCH]",
        (GameLanguage::Portuguese, "reusable_ap") => "Reutilizável (5 AP)",
        (GameLanguage::Spanish, "reusable_ap") => "Reutilizable (5 AP)",
        (GameLanguage::French, "reusable_ap") => "Réutilisable (5 AP)",
        (GameLanguage::German, "reusable_ap") => "Wiederverwendbar (5 AP)",
        (GameLanguage::Italian, "reusable_ap") => "Riutilizzabile (5 AP)",
        (_, "reusable_ap") => "Reusable (5 AP)",
        (GameLanguage::Portuguese, "empty_reload") => "VAZIO! [R]",
        (GameLanguage::Spanish, "empty_reload") => "¡VACÍO! [R]",
        (GameLanguage::French, "empty_reload") => "VIDE! [R]",
        (GameLanguage::German, "empty_reload") => "LEER! [R]",
        (GameLanguage::Italian, "empty_reload") => "VUOTO! [R]",
        (_, "empty_reload") => "EMPTY! [R]",
        (GameLanguage::Portuguese, "ammo_word") => "Mun.",
        (GameLanguage::Spanish, "ammo_word") => "Mun.",
        (GameLanguage::French, "ammo_word") => "Mun.",
        (GameLanguage::German, "ammo_word") => "Mun.",
        (GameLanguage::Italian, "ammo_word") => "Mun.",
        (_, "ammo_word") => "Ammo",
        (GameLanguage::Portuguese, "ai_thinking") => "TURNO INIMIGO...",
        (GameLanguage::Spanish, "ai_thinking") => "TURNO ENEMIGO...",
        (GameLanguage::French, "ai_thinking") => "TOUR ENNEMI...",
        (GameLanguage::German, "ai_thinking") => "FEINDZUG...",
        (GameLanguage::Italian, "ai_thinking") => "TURNO NEMICO...",
        (_, "ai_thinking") => "ENEMY TURN...",
        (GameLanguage::Portuguese, "pass_controls") => "PASSE OS CONTROLOS AO COMANDANTE",
        (GameLanguage::Spanish, "pass_controls") => "PASA LOS CONTROLES AL COMANDANTE",
        (GameLanguage::French, "pass_controls") => "PASSEZ LES COMMANDES AU COMMANDANT",
        (GameLanguage::German, "pass_controls") => "STEUERUNG AN KOMMANDANTEN ÜBERGEBEN",
        (GameLanguage::Italian, "pass_controls") => "PASSA I COMANDI AL COMANDANTE",
        (_, "pass_controls") => "PASS CONTROLS TO COMMANDER",
        (GameLanguage::Portuguese, "hotseat_sub") => "Fog of War oculta até estar pronto — prima [ENTER] / [ESPAÇO] ou clique",
        (GameLanguage::Spanish, "hotseat_sub") => "Niebla de guerra oculta — pulsa [ENTER] / [ESPACIO] o haz clic",
        (GameLanguage::French, "hotseat_sub") => "Brouillard de guerre masqué — appuyez sur [ENTRÉE] / [ESPACE] ou cliquez",
        (GameLanguage::German, "hotseat_sub") => "Kriegsnebel verborgen — [ENTER] / [LEERTASTE] drücken oder klicken",
        (GameLanguage::Italian, "hotseat_sub") => "Nebbia di guerra nascosta — premi [INVIO] / [SPAZIO] o clicca",
        (_, "hotseat_sub") => "Fog of War concealed until ready — press [ENTER] / [SPACE] or click below",
        (GameLanguage::Portuguese, "scroll_briefing") => "(Use a roda do rato para ler todo o briefing)",
        (GameLanguage::Spanish, "scroll_briefing") => "(Usa la rueda del ratón para leer todo el informe)",
        (GameLanguage::French, "scroll_briefing") => "(Molette de la souris pour lire tout le briefing)",
        (GameLanguage::German, "scroll_briefing") => "(Mausrad drehen für die gesamte Einsatzbesprechung)",
        (GameLanguage::Italian, "scroll_briefing") => "(Scorri la rotellina per leggere tutto il briefing)",
        (_, "scroll_briefing") => "(Scroll mouse wheel to read full briefing)",
        (GameLanguage::Portuguese, "soldiers_word") => "Soldados",
        (GameLanguage::Spanish, "soldiers_word") => "Soldados",
        (GameLanguage::French, "soldiers_word") => "Soldats",
        (GameLanguage::German, "soldiers_word") => "Soldaten",
        (GameLanguage::Italian, "soldiers_word") => "Soldati",
        (_, "soldiers_word") => "Soldiers",
        (_, "pause_btn") => "PAUSE [ESC]",
        _ => key,
    }
}

/// Authentic Pathway to Glory boot screen: weathered sepia `Bg.tc` + `logo.tc` crest +
/// all 6 official `data.pak` languages + Allied squad nationality/voice + Platoon Emblem selector!
pub fn draw_language_select_screen(
    pak: &PakArchive,
    db: &GameDatabase,
    assets: &mut RenderAssets,
    save: &CampaignSave,
) -> MenuAction {
    set_default_camera();
    gl_use_default_material();
    let sw = screen_width();
    let sh = screen_height();
    draw_ptg_menu_backdrop(pak, assets, Some("images/menu/Bg-us.tc"), true);

    let pw = (sw * 0.72).clamp(720.0, 1020.0);
    let ph = (sh * 0.84).clamp(560.0, 740.0);
    let px = (sw - pw) * 0.5;
    let py = (sh - ph) * 0.5;
    draw_panel(px, py, pw, ph);

    let lang = db.language;
    let pad = 28.0;
    let inner_w = pw - pad * 2.0;

    // Authentic `images/menu/logo.tc` crest on top-left + Header2 banner on right!
    let logo_h = 90.0;
    let logo_w = logo_h * (168.0 / 110.0);
    if let Some(logo) = assets.get_ui_hd(pak, "images/menu/logo.tc") {
        draw_texture_ex(
            &logo,
            px + pad,
            py + 14.0,
            WHITE,
            DrawTextureParams {
                dest_size: Some(vec2(logo_w, logo_h)),
                ..Default::default()
            },
        );
    }
    let hdr_x = px + pad + logo_w + 18.0;
    let hdr_w = (pw - pad * 2.0 - logo_w - 18.0).max(260.0);
    draw_ptg_header(pak, assets, hdr_x, py + 18.0, hdr_w, 54.0, loc(lang, "lang_title"));
    draw_text_fit(
        assets,
        loc(lang, "lang_sub"),
        hdr_x + 8.0,
        py + 96.0,
        hdr_w - 16.0,
        15,
        11,
        false,
        COL_MUTED,
    );
    draw_ptg_divider(pak, assets, px + pad, py + 112.0, inner_w);

    let mut act = MenuAction::None;

    // 1) 6 Official Game Languages (3x2 grid using authentic khaki-steel dogtag tabs!)
    draw_text_fit(
        assets,
        loc(lang, "choose_lang"),
        px + pad,
        py + 140.0,
        inner_w,
        16,
        12,
        true,
        COL_GOLD,
    );
    let l_cols = 3;
    let l_gap = 12.0;
    let l_w = (inner_w - l_gap * (l_cols as f32 - 1.0)) / l_cols as f32;
    let l_h = 50.0;
    for (idx, &gl) in GameLanguage::ALL.iter().enumerate() {
        let col = idx % l_cols;
        let row = idx / l_cols;
        let bx = px + pad + col as f32 * (l_w + l_gap);
        let by = py + 154.0 + row as f32 * (l_h + 10.0);
        let active = gl == lang;
        let label = format!("[{}]  {}", gl.code(), gl.native_name());
        if ptg_menu_button(pak, assets, bx, by, l_w, l_h, &label, active, false, false) {
            act = MenuAction::SelectLanguage(gl);
        }
    }

    // 2) Allied Squad Nationality/Voice Accent (left) + Authentic Platoon Emblem Picker (right)
    let v_top = py + 290.0;
    draw_ptg_divider(pak, assets, px + pad, v_top - 12.0, inner_w);

    let emb_panel_w = 216.0;
    let nat_area_w = (inner_w - emb_panel_w - 20.0).max(400.0);
    draw_text_fit(
        assets,
        loc(lang, "choose_voice"),
        px + pad,
        v_top + 14.0,
        nat_area_w,
        15,
        11,
        true,
        COL_GOLD,
    );

    let allied_nations = [
        ("U.S.A.", "U.S.A. (American)", "images/flags/Flag-us.tc"),
        ("England", "England (British)", "images/flags/Flag-eng.tc"),
        ("Canada", "Canada", "images/flags/Flag-can.tc"),
        ("Scotland", "Scotland", "images/flags/Flag-sco.tc"),
        ("Australia", "Australia", "images/flags/Flag-aus.tc"),
        ("France", "France (Français)", "images/flags/Flag-fra.tc"),
        ("Poland", "Poland (Polski)", "images/flags/Flag-pol.tc"),
        ("Wales", "Wales (Cymru)", "images/flags/Flag-wal.tc"),
        ("New Zealand", "New Zealand", "images/flags/Flag-newz.tc"),
    ];
    let n_cols = 3;
    let n_gap = 8.0;
    let n_w = (nat_area_w - n_gap * (n_cols as f32 - 1.0)) / n_cols as f32;
    let n_h = 42.0;
    for (idx, &(nat_key, nat_lbl, flag_path)) in allied_nations.iter().enumerate() {
        let col = idx % n_cols;
        let row = idx / n_cols;
        let bx = px + pad + col as f32 * (n_w + n_gap);
        let by = v_top + 28.0 + row as f32 * (n_h + 8.0);
        let active = save.squad_nation.eq_ignore_ascii_case(nat_key);
        if ptg_menu_button(pak, assets, bx, by, n_w, n_h, "", active, false, true) {
            act = MenuAction::SelectSquadNation(nat_key.to_string());
        }
        let lit_n = active || (!ui_hover_suppressed() && {
            let (mmx, mmy) = mouse_position();
            mmx >= bx && mmx <= bx + n_w && mmy >= by && mmy <= by + n_h
        });
        if let Some(flag) = assets.get_ui_hd(pak, flag_path) {
            draw_texture_ex(
                &flag,
                bx + 10.0,
                by + (n_h - 18.0) * 0.5,
                WHITE,
                DrawTextureParams {
                    dest_size: Some(vec2(26.0, 18.0)),
                    ..Default::default()
                },
            );
        }
        draw_text_fit(
            assets,
            nat_lbl,
            bx + 42.0,
            by + n_h * 0.5 + 5.0,
            (n_w - 50.0).max(40.0),
            15,
            10,
            true,
            if lit_n { COL_DARK_INK } else { COL_TEXT },
        );
    }

    // Authentic 20-Emblem Platoon Tag Selector (`images/menu/platoon_tags/platoontag-01..20.tc`)
    let ex = px + pad + nat_area_w + 20.0;
    draw_text_fit(
        assets,
        loc(lang, "platoon_tag_lbl"),
        ex,
        v_top + 14.0,
        emb_panel_w,
        15,
        11,
        true,
        COL_GOLD,
    );
    draw_rectangle(ex, v_top + 28.0, emb_panel_w, 138.0, COL_PANEL_ALT);
    draw_rectangle_lines(ex, v_top + 28.0, emb_panel_w, 138.0, 1.5, COL_BORDER);
    let tag_path = save.platoon_tag_tc();
    if let Some(ptex) = assets.get_ui_hd(pak, &tag_path) {
        draw_texture_ex(
            &ptex,
            ex + (emb_panel_w - 86.0) * 0.5,
            v_top + 40.0,
            WHITE,
            DrawTextureParams {
                dest_size: Some(vec2(86.0, 86.0)),
                ..Default::default()
            },
        );
    }
    if ui_button(assets, ex + 8.0, v_top + 66.0, 34.0, 36.0, "<", false, false, false) {
        act = MenuAction::CyclePlatoonTag(-1);
    }
    if ui_button(assets, ex + emb_panel_w - 42.0, v_top + 66.0, 34.0, 36.0, ">", false, false, false) {
        act = MenuAction::CyclePlatoonTag(1);
    }
    draw_text_centered_fit(
        assets,
        &format!("#{:02} / 20", save.platoon_tag.clamp(1, 20)),
        ex,
        v_top + 132.0,
        emb_panel_w,
        24.0,
        14,
        11,
        true,
        COL_TEXT,
    );

    draw_text_fit(
        assets,
        loc(lang, "voice_note"),
        px + pad,
        v_top + 188.0,
        inner_w,
        13,
        10,
        false,
        COL_MUTED,
    );

    // 3) Authentic Bottom Soft-Key Bar (`L-soft-badge.tc` primary left / `R-soft-badge.tc` skip right)
    let foot_y = py + ph - 62.0;
    let l_soft_w = (inner_w * 0.54).clamp(280.0, 480.0);
    let r_soft_w = (inner_w - l_soft_w - 20.0).clamp(200.0, 340.0);
    if ptg_soft_key_button(
        pak,
        assets,
        true,
        px + pad,
        foot_y,
        l_soft_w,
        46.0,
        loc(lang, "start_intro"),
        true,
    ) {
        act = MenuAction::ConfirmStartIntro;
    }
    if ptg_soft_key_button(
        pak,
        assets,
        false,
        px + pw - pad - r_soft_w,
        foot_y,
        r_soft_w,
        46.0,
        loc(lang, "skip_intro"),
        false,
    ) {
        act = MenuAction::ConfirmSkipIntro;
    }

    act
}

pub fn draw_title_screen(
    pak: &PakArchive,
    db: &GameDatabase,
    assets: &mut RenderAssets,
    save: &CampaignSave,
    muted: bool,
    modal_open: bool,
) -> MenuAction {
    set_ui_hover_suppressed(modal_open);
    set_default_camera();
    gl_use_default_material();
    let sw = screen_width();
    let sh = screen_height();
    draw_ptg_menu_backdrop(pak, assets, Some("images/menu/Bg-us.tc"), true);
    draw_rectangle(0.0, sh - 34.0, sw, 34.0, Color::new(0.05, 0.05, 0.04, 0.86));

    let margin_x = (sw * 0.04).clamp(24.0, 64.0);
    let top_y = (sh * 0.065).clamp(32.0, 74.0);
    let panel_h = (sh - top_y - 52.0).max(500.0);

    // Left Command Panel with Authentic `images/menu/logo.tc` Crest & Khaki Folder-Tab Buttons!
    let lw = (sw * 0.37).clamp(390.0, 560.0);
    draw_panel(margin_x, top_y, lw, panel_h);

    let pad = 24.0;
    let inner_w = lw - pad * 2.0;

    let logo_h = (panel_h * 0.22).clamp(96.0, 148.0);
    let logo_w = (logo_h * (168.0 / 110.0)).min(inner_w * 0.88);
    if let Some(logo) = assets.get_ui_hd(pak, "images/menu/logo.tc") {
        draw_texture_ex(
            &logo,
            margin_x + (lw - logo_w) * 0.5,
            top_y + 14.0,
            WHITE,
            DrawTextureParams {
                dest_size: Some(vec2(logo_w, logo_h)),
                ..Default::default()
            },
        );
    }
    let sub_y = top_y + 14.0 + logo_h + 18.0;
    draw_text_centered_fit(
        assets,
        "REFORGED 4x HD  •  NOKIA N-GAGE CLASSIC",
        margin_x + pad,
        sub_y - 16.0,
        inner_w,
        22.0,
        14,
        11,
        true,
        COL_GOLD,
    );
    draw_ptg_divider(pak, assets, margin_x + pad, sub_y + 10.0, inner_w);

    let lang = db.language;
    let mut act = MenuAction::None;
    let btn_area_top = sub_y + 20.0;
    let quote_reserve = if db.loadscreen_quotes.is_empty() { 16.0 } else { 44.0 };
    let btn_area_h = (panel_h - (btn_area_top - top_y) - quote_reserve).max(260.0);
    let gap = 7.0;
    let btn_h = ((btn_area_h - gap * 6.0) / 7.0).clamp(34.0, 48.0);

    let mut by = btn_area_top;
    if ptg_menu_button(
        pak,
        assets,
        margin_x + pad,
        by,
        inner_w,
        btn_h,
        loc(lang, "campaign_btn"),
        true,
        false,
        true,
    ) {
        act = MenuAction::OpenCampaign;
    }
    by += btn_h + gap;
    if ptg_menu_button(
        pak,
        assets,
        margin_x + pad,
        by,
        inner_w,
        btn_h,
        loc(lang, "skirmish_btn"),
        false,
        false,
        true,
    ) {
        act = MenuAction::OpenSkirmish;
    }
    by += btn_h + gap;
    let half_w = (inner_w - 10.0) * 0.5;
    if ptg_menu_button(
        pak,
        assets,
        margin_x + pad,
        by,
        half_w,
        btn_h,
        &format!("{} ({})", loc(lang, "lang_voice_btn"), lang.code()),
        false,
        false,
        false,
    ) {
        act = MenuAction::OpenLanguageSelect;
    }
    if ptg_menu_button(
        pak,
        assets,
        margin_x + pad + half_w + 10.0,
        by,
        half_w,
        btn_h,
        loc(lang, "watch_intro_btn"),
        false,
        false,
        false,
    ) {
        act = MenuAction::WatchIntro;
    }
    by += btn_h + gap;
    if ptg_menu_button(
        pak,
        assets,
        margin_x + pad,
        by,
        half_w,
        btn_h,
        loc(lang, "help_btn"),
        false,
        false,
        false,
    ) {
        act = MenuAction::OpenHelp;
    }
    if ptg_menu_button(
        pak,
        assets,
        margin_x + pad + half_w + 10.0,
        by,
        half_w,
        btn_h,
        loc(lang, "credits_btn"),
        false,
        false,
        false,
    ) {
        act = MenuAction::WatchCredits;
    }
    by += btn_h + gap;
    if ptg_menu_button(
        pak,
        assets,
        margin_x + pad,
        by,
        inner_w,
        btn_h,
        &format!("FILTER [F2]: {}", assets.filter_mode.label()),
        false,
        false,
        true,
    ) {
        act = MenuAction::ToggleFilter;
    }
    by += btn_h + gap;
    if ptg_menu_button(
        pak,
        assets,
        margin_x + pad,
        by,
        inner_w,
        btn_h,
        if muted {
            "AUDIO [F3]: MUTED"
        } else {
            "AUDIO [F3]: ORIGINAL .SPC VOICES & MUSIC"
        },
        false,
        false,
        true,
    ) {
        act = MenuAction::ToggleMute;
    }
    by += btn_h + gap;
    if ptg_menu_button(
        pak,
        assets,
        margin_x + pad,
        by,
        inner_w,
        btn_h,
        loc(lang, "exit_btn"),
        false,
        true,
        true,
    ) {
        act = MenuAction::Quit;
    }
    // Authentic rotating WWII quote (`data/textfile/loadscreen/quotes.txt` -> `id_0181..id_0195`)!
    if !db.loadscreen_quotes.is_empty() {
        let qidx = ((get_time() as usize) / 14) % db.loadscreen_quotes.len();
        draw_text_fit(
            assets,
            &format!("\"{}\"", db.loadscreen_quotes[qidx]),
            margin_x + pad,
            top_y + panel_h - 14.0,
            inner_w,
            12,
            9,
            false,
            COL_MUTED,
        );
    }

    // Right Platoon Dossier Panel: Header2 + Clickable Platoon Emblem + HD Portraits + Rank Chevrons + Branch Patches + Medals!
    let rx = margin_x + lw + 24.0;
    let rw = (sw - rx - margin_x).max(380.0);
    draw_panel(rx, top_y, rw, panel_h);

    let ptag_sz = 64.0;
    let ptag_x = rx + 20.0;
    let ptag_y = top_y + 14.0;
    let ptag_path = save.platoon_tag_tc();
    if let Some(ptex) = assets.get_ui_hd(pak, &ptag_path) {
        draw_texture_ex(
            &ptex,
            ptag_x,
            ptag_y,
            WHITE,
            DrawTextureParams {
                dest_size: Some(vec2(ptag_sz, ptag_sz)),
                ..Default::default()
            },
        );
        draw_rectangle_lines(ptag_x, ptag_y, ptag_sz, ptag_sz, 1.8, COL_BORDER);
        let (mx, my) = mouse_position();
        if mx >= ptag_x && mx <= ptag_x + ptag_sz && my >= ptag_y && my <= ptag_y + ptag_sz && is_mouse_button_pressed(MouseButton::Left) {
            act = MenuAction::CyclePlatoonTag(1);
        }
    }
    draw_ptg_header(
        pak,
        assets,
        ptag_x + ptag_sz + 14.0,
        top_y + 14.0,
        rw - ptag_sz - 54.0,
        40.0,
        &format!("{}  —  {}", save.squad_name, save.squad_nation),
    );
    draw_text_fit(
        assets,
        &format!(
            "{}/14   •   {} Kills   •   {}",
            save.completed_missions.len(),
            save.total_kills,
            loc(lang, "click_branch")
        ),
        ptag_x + ptag_sz + 18.0,
        top_y + 72.0,
        rw - ptag_sz - 60.0,
        13,
        10,
        false,
        COL_MUTED,
    );
    draw_ptg_divider(pak, assets, rx + 20.0, top_y + 84.0, rw - 40.0);

    let cols = 2;
    let card_gap_x = 12.0;
    let card_gap_y = 10.0;
    let card_w = (rw - 44.0 - card_gap_x) / cols as f32;
    let grid_h = panel_h - 106.0;
    let card_h = ((grid_h - card_gap_y * 3.0) / 4.0).clamp(80.0, 148.0);

    for (idx, s) in save.roster.iter().take(8).enumerate() {
        let col = idx % cols;
        let row = idx / cols;
        let cx = rx + 22.0 + col as f32 * (card_w + card_gap_x);
        let cy = top_y + 96.0 + row as f32 * (card_h + card_gap_y);
        // Subtle authentic Soldier-grid-badge weathered steel texture background
        if let Some(bg_card) = assets.get_ui_hd(pak, "images/menu/Soldier-grid-badge.tc") {
            draw_texture_ex(
                &bg_card,
                cx,
                cy,
                Color::new(0.28, 0.27, 0.22, 0.94),
                DrawTextureParams {
                    dest_size: Some(vec2(card_w, card_h)),
                    ..Default::default()
                },
            );
        } else {
            draw_rectangle(cx, cy, card_w, card_h, COL_PANEL_ALT);
        }
        draw_rectangle_lines(cx, cy, card_w, card_h, 1.4, COL_BORDER);

        let ph = card_h - 14.0;
        let pw = (ph * 0.86).min(card_w * 0.30);
        if let Some(face) = assets.get_portrait(pak, &s.face_tc) {
            draw_portrait_framed(&face, cx + 7.0, cy + 7.0, pw, ph, COL_BORDER);
        }

        // Authentic Tall Rank Chevron (`images/ranks/tall/Rank-us-XX.tc`) right beside portrait!
        let r_path = rank_chevron_tc(s.rank, Faction::Allies);
        let bsz = 24.0;
        let r_w = 22.0;
        let r_h = (ph * 0.72).clamp(20.0, (card_h - bsz - 20.0).clamp(20.0, 48.0));
        if let Some(rtex) = assets.get_ui_hd(pak, &r_path) {
            draw_texture_ex(
                &rtex,
                cx + 11.0 + pw,
                cy + 8.0,
                WHITE,
                DrawTextureParams {
                    dest_size: Some(vec2(r_w, r_h)),
                    ..Default::default()
                },
            );
        }
        // Authentic Branch Insignia (`images/branches/*.tc`) right under Rank Chevron (CLICKABLE to change specialty!)
        let bx_ic = cx + 11.0 + pw;
        let by_ic = cy + card_h - bsz - 7.0;
        let (mx_r, my_r) = mouse_position();
        let b_hov = mx_r >= bx_ic - 2.0 && mx_r <= bx_ic + bsz + 2.0 && my_r >= by_ic - 2.0 && my_r <= by_ic + bsz + 2.0;
        if let Some(btex) = assets.get_ui_hd(pak, branch_icon_tc(&s.branch)) {
            draw_texture_ex(
                &btex,
                bx_ic,
                by_ic,
                if b_hov { Color::new(1.0, 0.96, 0.72, 1.0) } else { WHITE },
                DrawTextureParams {
                    dest_size: Some(vec2(bsz, bsz)),
                    ..Default::default()
                },
            );
            if b_hov {
                draw_rectangle_lines(bx_ic - 1.5, by_ic - 1.5, bsz + 3.0, bsz + 3.0, 1.5, COL_GOLD);
            }
        }
        if b_hov && is_mouse_button_pressed(MouseButton::Left) {
            act = MenuAction::CycleSoldierBranch(idx);
        }

        let tx = cx + pw + r_w + 18.0;
        let flag_reserve = 38.0;
        let text_w = (card_w - (tx - cx) - 10.0).max(40.0);

        if let Some(flag) = assets.get_ui_hd(pak, &s.flag_tc) {
            draw_texture_ex(
                &flag,
                cx + card_w - 36.0,
                cy + 8.0,
                WHITE,
                DrawTextureParams {
                    dest_size: Some(vec2(28.0, 19.0)),
                    ..Default::default()
                },
            );
        }

        draw_text_fit(
            assets,
            &format!("{} {}", s.rank_name(), s.name),
            tx,
            cy + card_h * 0.28,
            (text_w - flag_reserve).max(40.0),
            16,
            11,
            true,
            WHITE,
        );
        draw_text_fit(
            assets,
            s.branch_label(),
            tx,
            cy + card_h * 0.53,
            text_w,
            14,
            11,
            true,
            COL_GOLD,
        );
        draw_text_fit(
            assets,
            // Individual attributes (soldier_data.txt) and the four weapon skills (Light/Heavy/Sniper/Grenade).
            &format!(
                "AP {}  HP {}  •  L{} H{} S{} G{}  •  {}K",
                s.base_ap, s.base_hp, s.skills.light, s.skills.heavy, s.skills.sniper, s.skills.grenade, s.kills
            ),
            tx,
            cy + card_h * 0.77,
            (text_w - (s.medals.len().min(4) as f32 * 18.0)).max(48.0),
            13,
            10,
            false,
            COL_MUTED,
        );
        // Authentic earned US WWII Medal Ribbons (`images/medals/Icon-medal-us-00X.tc`)!
        for (mi, med) in s.medals.iter().take(4).enumerate() {
            if let Some(mtex) = assets.get_ui_hd(pak, medal_icon_tc(med)) {
                draw_texture_ex(
                    &mtex,
                    cx + card_w - 22.0 - mi as f32 * 17.0,
                    cy + card_h - 32.0,
                    WHITE,
                    DrawTextureParams {
                        dest_size: Some(vec2(14.0, 26.0)),
                        ..Default::default()
                    },
                );
            }
        }
    }

    draw_text_fit(
        assets,
        "Controls: WASD/Arrows Pan  |  Wheel Zoom  |  Left-Click Select/Move/Lock Target  |  Up/Down Aim AP  |  [6]/[F] Fire  |  [8]/[0] or Z/X/C Stance  |  [9]/[L] Watch  |  [R] Reload  |  [E] Mount  |  [B] Battle Map  |  Enter End Turn",
        20.0,
        sh - 11.0,
        sw - 40.0,
        13,
        10,
        false,
        COL_MUTED,
    );

    set_ui_hover_suppressed(false);
    act
}

pub fn draw_campaign_screen(
    pak: &PakArchive,
    db: &GameDatabase,
    assets: &mut RenderAssets,
    save: &CampaignSave,
    selected_mission: &mut usize,
    briefing_scroll: &mut usize,
) -> MenuAction {
    set_default_camera();
    gl_use_default_material();
    let sw = screen_width();
    let sh = screen_height();
    draw_ptg_menu_backdrop(pak, assets, Some("images/menu/Bg-us.tc"), false);

    // Authentic torn Header2 banner + Right Soft-Key Back plate
    let pad = 24.0;
    let lang = db.language;
    draw_ptg_header(pak, assets, pad, 16.0, sw - pad * 2.0 - 200.0, 60.0, loc(lang, "camp_hdr"));
    let mut act = MenuAction::None;
    if ptg_soft_key_button(pak, assets, false, sw - pad - 190.0, 22.0, 190.0, 48.0, loc(lang, "back_menu"), false) {
        act = MenuAction::BackToTitle;
    }

    // Left Mission List (14 operations)
    let lx = pad;
    let ly = 94.0;
    let lw = (sw * 0.35).clamp(340.0, 520.0);
    let lh = sh - ly - 22.0;
    draw_panel(lx, ly, lw, lh);
    draw_text_fit(
        assets,
        loc(lang, "select_op"),
        lx + 18.0,
        ly + 32.0,
        lw - 36.0,
        17,
        13,
        true,
        COL_GOLD,
    );

    let list_top = ly + 44.0;
    let list_h = lh - 56.0;
    let count = db.sp_missions.len().max(1);
    let row_gap = 4.0;
    let row_h = ((list_h - row_gap * (count as f32 - 1.0)) / count as f32).clamp(22.0, 48.0);
    for (idx, m) in db.sp_missions.iter().enumerate() {
        let ry = list_top + idx as f32 * (row_h + row_gap);
        let done = save.completed_missions.contains(&idx);
        let lbl = if done {
            format!("[DONE]  {}", m.title)
        } else {
            m.title.clone()
        };
        if ptg_menu_button(pak, assets, lx + 14.0, ry, lw - 28.0, row_h, &lbl, *selected_mission == idx, false, true)
            && *selected_mission != idx {
                *selected_mission = idx;
                *briefing_scroll = 0;
            }
    }

    // Right Mission Briefing + Original Tactical Map + Deploying Squad Portraits!
    let rx = lx + lw + 20.0;
    let rw = sw - rx - pad;
    draw_panel(rx, ly, rw, lh);

    if let Some(m) = db.sp_missions.get(*selected_mission) {
        let time_lbl = db
            .level_times
            .get(&m.level_file.to_ascii_lowercase())
            .map(|s| s.as_str())
            .unwrap_or(&m.level_file);
        draw_text_fit(assets, &m.title, rx + 24.0, ly + 40.0, rw - 48.0, 26, 16, true, WHITE);
        draw_text_fit(
            assets,
            &format!("{}   •   {} {}   •   {}", time_lbl, m.soldier_count, loc(lang, "soldiers_word"), m.level_file),
            rx + 24.0,
            ly + 66.0,
            rw - 48.0,
            16,
            12,
            true,
            COL_GOLD,
        );
        draw_line(rx + 20.0, ly + 80.0, rx + rw - 20.0, ly + 80.0, 1.5, COL_BORDER);

        // Upper content area (Map left + Briefing text right)
        let upper_y = ly + 94.0;
        let deploy_strip_h = 132.0;
        let upper_h = (lh - 110.0 - deploy_strip_h - 14.0).max(200.0);

        let map_w = (rw * 0.42).clamp(220.0, 420.0);
        let map_h = (map_w * 0.90).min(upper_h);
        if let Some(bmap) = assets.get_ui_hd(pak, &m.briefing_map_tc) {
            draw_rectangle(rx + 22.0, upper_y, map_w + 8.0, map_h + 8.0, COL_BG_DARK);
            draw_texture_cover(&bmap, rx + 26.0, upper_y + 4.0, map_w, map_h, WHITE);
            draw_rectangle_lines(rx + 22.0, upper_y, map_w + 8.0, map_h + 8.0, 2.0, COL_BORDER);
        }

        let tx = rx + map_w + 48.0;
        let tw = (rw - map_w - 72.0).max(180.0);
        draw_text_fit(assets, loc(lang, "intel_brief"), tx, upper_y + 18.0, tw, 17, 13, true, COL_GOLD);
        let (_, wy) = mouse_wheel();
        if wy < -0.1 {
            *briefing_scroll = briefing_scroll.saturating_add(2);
        } else if wy > 0.1 {
            *briefing_scroll = briefing_scroll.saturating_sub(2);
        }
        let max_scroll = draw_wrapped_text_clipped(
            assets,
            &m.briefing,
            tx,
            upper_y + 30.0,
            tw,
            upper_h - 46.0,
            16,
            *briefing_scroll,
            COL_TEXT,
        );
        *briefing_scroll = (*briefing_scroll).min(max_scroll);
        if max_scroll > 0 {
            draw_text_fit(
                assets,
                loc(lang, "scroll_briefing"),
                tx,
                upper_y + upper_h - 4.0,
                tw,
                12,
                10,
                false,
                COL_MUTED,
            );
        }

        // Bottom Deploy Squad Strip (HD Portraits + Deploy Button!)
        let sy = ly + lh - deploy_strip_h - 14.0;
        draw_line(rx + 20.0, sy, rx + rw - 20.0, sy, 1.5, COL_BORDER);
        draw_text_fit(assets, loc(lang, "squad_assigned"), rx + 24.0, sy + 24.0, rw - 320.0, 15, 12, true, COL_GOLD);

        let deploy_btn_w = (rw * 0.28).clamp(196.0, 240.0);
        let strip_avail_w = (rw - deploy_btn_w - 64.0).max(180.0);
        let n_show = m.soldier_count.min(save.roster.len()).max(1);
        let p_gap = if n_show >= 7 { 4.0 } else { 8.0 };
        let p_w = ((strip_avail_w - p_gap * (n_show as f32 - 1.0)) / n_show as f32).clamp(26.0, 86.0);
        let p_h = 84.0;
        for (i, s) in save.roster.iter().take(n_show).enumerate() {
            let px = rx + 24.0 + i as f32 * (p_w + p_gap);
            let py = sy + 34.0;
            if let Some(face) = assets.get_portrait(pak, &s.face_tc) {
                draw_portrait_framed(&face, px, py, p_w, p_h - 18.0, COL_BORDER);
            }
            draw_text_fit(assets, &s.name, px, py + p_h - 2.0, p_w, 12, 10, false, COL_TEXT);
        }

        if ptg_soft_key_button(
            pak,
            assets,
            true,
            rx + rw - deploy_btn_w - 24.0,
            sy + 44.0,
            deploy_btn_w,
            56.0,
            loc(db.language, "deploy_btn"),
            true,
        ) {
            act = MenuAction::StartCampaignMission(*selected_mission);
        }
    }

    act
}

pub fn draw_skirmish_screen(
    pak: &PakArchive,
    db: &GameDatabase,
    assets: &mut RenderAssets,
    selected_map: &mut usize,
    hotseat: &mut bool,
    player_faction: &mut Faction,
    briefing_scroll: &mut usize,
) -> MenuAction {
    set_default_camera();
    gl_use_default_material();
    let sw = screen_width();
    let sh = screen_height();
    let lobby_flag = if *hotseat {
        "images/menu/gamelobby-hotseat.tc"
    } else if *player_faction == Faction::Axis {
        "images/menu/Bg-german.tc"
    } else {
        "images/menu/Bg-us.tc"
    };
    draw_ptg_menu_backdrop(pak, assets, Some(lobby_flag), false);

    let pad = 24.0;
    let lang = db.language;
    draw_ptg_header(pak, assets, pad, 16.0, sw - pad * 2.0 - 200.0, 60.0, loc(lang, "skirm_hdr"));
    let mut act = MenuAction::None;
    if ptg_soft_key_button(pak, assets, false, sw - pad - 190.0, 22.0, 190.0, 48.0, loc(lang, "back_menu"), false) {
        act = MenuAction::BackToTitle;
    }

    let gx = pad;
    let gy = 94.0;
    let full_w = sw - pad * 2.0;
    let gh = sh - gy - 108.0;
    // Map grid on the left, original briefing of the selected map on the right.
    let brief_w = (full_w * 0.36).clamp(300.0, 560.0);
    let gw = full_w - brief_w - 14.0;
    draw_panel(gx, gy, gw, gh);
    draw_skirmish_briefing(pak, db, assets, *selected_map, gx + gw + 14.0, gy, brief_w, gh, briefing_scroll);

    let cols = 3;
    let rows = 4;
    let gap_x = 14.0;
    let gap_y = 12.0;
    let cw = (gw - 36.0 - gap_x * (cols as f32 - 1.0)) / cols as f32;
    let ch = (gh - 36.0 - gap_y * (rows as f32 - 1.0)) / rows as f32;
    let (mx, my) = mouse_position();

    for (idx, mp) in db.mp_maps.iter().enumerate() {
        let c = idx % cols;
        let r = idx / cols;
        let x = gx + 18.0 + c as f32 * (cw + gap_x);
        let y = gy + 18.0 + r as f32 * (ch + gap_y);
        let sel = *selected_map == idx;
        let hov = mx >= x && mx <= x + cw && my >= y && my <= y + ch;
        // Card: dark plate, HD aerial battle map (falls back to the tiny original icon), caption strip.
        let lift = if hov && !sel { -2.0 } else { 0.0 };
        let y = y + lift;
        draw_rectangle(x + 4.0, y + 5.0 - lift, cw, ch, Color::new(0.0, 0.0, 0.0, 0.35));
        skin::concrete_plate(
            Shape::Rect,
            x,
            y,
            cw,
            ch,
            if sel {
                Color::new(0.95, 0.80, 0.42, 1.0)
            } else if hov {
                Color::new(0.58, 0.56, 0.48, 1.0)
            } else {
                Color::new(0.34, 0.33, 0.28, 1.0)
            },
            false,
        );
        let (ix, iy, iw, ih) = (x + 5.0, y + 5.0, cw - 10.0, ch - 37.0);
        draw_rectangle(ix - 1.0, iy - 1.0, iw + 2.0, ih + 2.0, Color::new(0.02, 0.02, 0.015, 1.0));
        let aerial = db
            .ingame_levelmaps
            .get(&mp.level_file.to_ascii_lowercase())
            .cloned()
            .and_then(|(p, crop_h)| assets.get_ui_hd_cropped(pak, &p, crop_h));
        let map_tint = if sel || hov { WHITE } else { Color::new(0.80, 0.78, 0.72, 1.0) };
        if let Some(tex) = aerial {
            draw_texture_cover(&tex, ix, iy, iw, ih, map_tint);
        } else if let Some(ic) = assets.get_ui_hd(pak, &mp.icon_tc) {
            draw_texture_cover(&ic, ix, iy, iw, ih, map_tint);
        }
        // Inner shadow on the photo so it looks inset in the plate
        draw_rectangle(ix, iy, iw, 3.0, Color::new(0.0, 0.0, 0.0, 0.35));
        draw_rectangle(ix, iy, 2.0, ih, Color::new(0.0, 0.0, 0.0, 0.25));
        draw_rectangle(x + 3.0, y + ch - 31.0, cw - 6.0, 28.0, Color::new(0.04, 0.04, 0.03, 0.86));
        draw_text_fit(
            assets,
            &mp.name,
            x + 11.0,
            y + ch - 11.0,
            cw - 22.0,
            16,
            11,
            true,
            Color::new(0.0, 0.0, 0.0, 0.8),
        );
        draw_text_fit(
            assets,
            &mp.name,
            x + 10.0,
            y + ch - 12.0,
            cw - 20.0,
            16,
            11,
            true,
            if sel { COL_GOLD } else { WHITE },
        );
        if sel {
            draw_rectangle_lines(x - 2.0, y - 2.0, cw + 4.0, ch + 4.0, 2.0, COL_GOLD);
            draw_rectangle_lines(x - 4.0, y - 4.0, cw + 8.0, ch + 8.0, 1.0, Color::new(0.95, 0.80, 0.36, 0.35));
        } else if hov {
            draw_rectangle_lines(x - 1.0, y - 1.0, cw + 2.0, ch + 2.0, 1.5, Color::new(0.95, 0.80, 0.36, 0.7));
        }
        if hov && is_mouse_button_pressed(MouseButton::Left) && *selected_map != idx {
            *selected_map = idx;
            *briefing_scroll = 0;
        }
    }

    // Bottom launch bar (responsive proportional layout so buttons NEVER overlap at < 1103px!)
    let by = sh - 92.0;
    let bar_w = sw - pad * 2.0;
    draw_panel(pad, by, bar_w, 74.0);
    let launch_w = (bar_w * 0.22).clamp(210.0, 252.0);
    let left_avail = (bar_w - launch_w - 52.0).max(320.0);
    let mode_w = (left_avail * 0.26).clamp(110.0, 205.0);
    let fac_w = (left_avail * 0.20).clamp(96.0, 155.0);
    let bgap = 10.0;
    let x1 = pad + 18.0;
    let x2 = x1 + mode_w + bgap;
    let x3 = x2 + mode_w + bgap * 2.0;
    let x4 = x3 + fac_w + bgap;
    if ptg_menu_button(pak, assets, x1, by + 15.0, mode_w, 44.0, loc(lang, "vs_ai"), !*hotseat, false, false) {
        *hotseat = false;
    }
    if ptg_menu_button(pak, assets, x2, by + 15.0, mode_w, 44.0, loc(lang, "hotseat_2p"), *hotseat, false, false) {
        *hotseat = true;
    }
    if !*hotseat {
        if ptg_menu_button(
            pak,
            assets,
            x3,
            by + 15.0,
            fac_w,
            44.0,
            loc(lang, "play_allies"),
            *player_faction == Faction::Allies,
            false,
            false,
        ) {
            *player_faction = Faction::Allies;
        }
        if ptg_menu_button(
            pak,
            assets,
            x4,
            by + 15.0,
            fac_w,
            44.0,
            loc(lang, "play_axis"),
            *player_faction == Faction::Axis,
            false,
            false,
        ) {
            *player_faction = Faction::Axis;
        }
    }
    if ptg_soft_key_button(pak, assets, true, sw - pad - launch_w - 18.0, by + 13.0, launch_w, 48.0, loc(lang, "start_battle"), true) {
        act = MenuAction::StartSkirmish {
            map_idx: *selected_map,
            hotseat: *hotseat,
            player_faction: *player_faction,
        };
    }

    act
}

/// Right-hand briefing panel of the skirmish screen: the original briefing map and text
/// (`images/level_maps/mp<N>_briefing.tc`, `data/textfile/briefing/mp_level<N>_textscreen_*.txt`).
#[allow(clippy::too_many_arguments)]
fn draw_skirmish_briefing(
    pak: &PakArchive,
    db: &GameDatabase,
    assets: &mut RenderAssets,
    idx: usize,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    scroll: &mut usize,
) {
    draw_panel(x, y, w, h);
    let Some(mp) = db.mp_maps.get(idx) else {
        return;
    };
    let inner_x = x + 16.0;
    let inner_w = w - 32.0;
    draw_text_fit(assets, &mp.name, inner_x, y + 30.0, inner_w, 20, 13, true, COL_GOLD);
    draw_rectangle(inner_x, y + 40.0, inner_w, 1.0, COL_BORDER);
    let mut ty = y + 50.0;
    if let Some(tex) = assets.get_ui_hd(pak, &mp.briefing_map_tc) {
        let aspect = tex.width() / tex.height().max(1.0);
        let max_h = (h * 0.42).min(inner_w / aspect.max(0.1));
        let (mw, mh) = (max_h * aspect, max_h);
        let mx = inner_x + (inner_w - mw) * 0.5;
        draw_rectangle(mx - 3.0, ty - 3.0, mw + 6.0, mh + 6.0, Color::new(0.02, 0.02, 0.015, 1.0));
        draw_texture_cover(&tex, mx, ty, mw, mh, WHITE);
        draw_rectangle_lines(mx - 3.0, ty - 3.0, mw + 6.0, mh + 6.0, 1.5, COL_BORDER);
        ty += mh + 14.0;
    }
    let (mx, my) = mouse_position();
    if mx >= x && mx <= x + w && my >= y && my <= y + h {
        let (_, wy) = mouse_wheel();
        if wy < -0.1 {
            *scroll = scroll.saturating_add(2);
        } else if wy > 0.1 {
            *scroll = scroll.saturating_sub(2);
        }
    }
    let max_scroll = draw_wrapped_text_clipped(assets, &mp.briefing, inner_x, ty, inner_w, (y + h - 14.0 - ty).max(20.0), 15, *scroll, COL_TEXT);
    *scroll = (*scroll).min(max_scroll);
}

pub enum HudAction {
    None,
    SelectUnit(usize),
    SetActionMode(ActionMode),
    SetStance(Stance),
    SelectWeapon(usize),
    CycleAimBonus,
    Reload,
    MountOrDismount,
    ToggleBigMap,
    EndTurn,
    ToggleFilter,
    ToggleMute,
    OpenPauseMenu,
    ExitBattle,
    NextCampaignMission,
}

pub fn draw_battle_hud(
    world: &BattleWorld,
    cam: &mut BattleCamera,
    pak: &PakArchive,
    db: &GameDatabase,
    assets: &mut RenderAssets,
    action_mode: ActionMode,
    muted: bool,
    overlay_active: bool,
    target_lock_active: bool,
    debrief: Option<&MissionDebriefSummary>,
) -> (HudAction, bool) {
    set_ui_hover_suppressed(overlay_active);
    set_default_camera();
    gl_use_default_material();
    let sw = screen_width();
    let sh = screen_height();
    let (mx, my) = mouse_position();
    let mut act = HudAction::None;

    // 1) Authentic Pathway to Glory Cast-Stone Top Bar (46px — textured with real `Header.tc`!)
    // Torn-edged concrete header (`Header2.tc` silhouette), soft shadow onto the battlefield.
    skin::vgrad(0.0, 46.0, sw, 10.0, Color::new(0.0, 0.0, 0.0, 0.45), Color::new(0.0, 0.0, 0.0, 0.0));
    skin::concrete_plate(Shape::Torn, -2.0, -2.0, sw + 4.0, 52.0, Color::new(0.60, 0.58, 0.51, 1.0), false);
    skin::vgrad(0.0, 0.0, sw, 46.0, Color::new(0.0, 0.0, 0.0, 0.0), Color::new(0.0, 0.0, 0.0, 0.16));

    let allies_n = world
        .units
        .iter()
        .filter(|u| u.is_operational() && u.faction == Faction::Allies)
        .count();
    let axis_n = world
        .units
        .iter()
        .filter(|u| u.is_operational() && u.faction == Faction::Axis)
        .count();
    let fac_col = if world.active_faction == Faction::Allies {
        Color::new(0.52, 0.96, 0.48, 1.0)
    } else {
        Color::new(1.0, 0.48, 0.38, 1.0)
    };
    let turn_box_w = 212.0;
    draw_ptg_recessed_well(8.0, 6.0, turn_box_w, 34.0, Color::new(0.11, 0.11, 0.09, 0.92));
    skin::hgrad(9.0, 7.0, turn_box_w * 0.7, 32.0, Color::new(fac_col.r * 0.35, fac_col.g * 0.35, fac_col.b * 0.35, 0.45), Color::new(0.0, 0.0, 0.0, 0.0));
    draw_rectangle(9.0, 37.0, turn_box_w - 2.0, 2.0, Color::new(fac_col.r, fac_col.g, fac_col.b, 0.85));
    let turn_flag_tc = if world.active_faction == Faction::Allies {
        "images/flags/Flag-us.tc"
    } else {
        "images/flags/Flag-ger.tc"
    };
    if let Some(ftex) = assets.get_ui_hd(pak, turn_flag_tc) {
        draw_texture_ex(
            &ftex,
            14.0,
            13.0,
            WHITE,
            DrawTextureParams {
                dest_size: Some(vec2(24.0, 20.0)),
                ..Default::default()
            },
        );
    }
    let top_lang = db.language;
    let fac_loc = if world.active_faction == Faction::Allies {
        loc(top_lang, "allies_word")
    } else {
        loc(top_lang, "axis_word")
    };
    draw_text_shadow_fit(
        assets,
        &format!("{} {} {}", fac_loc, loc(top_lang, "turn_word"), world.turn_number),
        44.0,
        29.0,
        turn_box_w - 42.0,
        18,
        13,
        true,
        fac_col,
    );
    let top_right_btns_w = 432.0;
    let intel_x = turn_box_w + 16.0;
    let intel_w = (sw - intel_x - top_right_btns_w - 8.0).max(120.0);
    draw_ptg_recessed_well(intel_x, 6.0, intel_w, 34.0, Color::new(0.11, 0.11, 0.09, 0.88));
    let capt_hs = world.hotspots.iter().filter(|h| !h.is_sp_marker).count();
    let hs_str = if capt_hs > 0 {
        let owned = world
            .hotspots
            .iter()
            .filter(|h| !h.is_sp_marker && h.owner == Some(Faction::Allies))
            .count();
        format!("  •  RP: {}/{}", owned, capt_hs)
    } else {
        String::new()
    };
    draw_text_shadow_fit(
        assets,
        &format!(
            "{}: {}  •  {}: {}{}  •  {}",
            loc(top_lang, "allies_word"),
            allies_n,
            loc(top_lang, "axis_word"),
            axis_n,
            hs_str,
            world.objective_text
        ),
        intel_x + 10.0,
        28.0,
        intel_w - 20.0,
        15,
        11,
        false,
        COL_TEXT,
    );

    if ptg_hud_button(
        pak,
        assets,
        sw - 424.0,
        7.0,
        192.0,
        32.0,
        &format!("F2: {}", assets.filter_mode.label()),
        false,
        false,
        false,
    ) {
        act = HudAction::ToggleFilter;
    }
    if ptg_hud_button(
        pak,
        assets,
        sw - 224.0,
        7.0,
        98.0,
        32.0,
        if muted { "F3: MUTE" } else { "F3: SFX" },
        false,
        false,
        false,
    ) {
        act = HudAction::ToggleMute;
    }
    if ptg_hud_button(
        pak,
        assets,
        sw - 118.0,
        7.0,
        108.0,
        32.0,
        loc(db.language, "pause_btn"),
        false,
        true,
        false,
    ) {
        act = HudAction::OpenPauseMenu;
    }

    // 2) Top-Right Interactive Tactical Minimap (authentic weathered cast-stone PtG casing + live FoW!)
    let mm_sz = 200.0;
    let mm_x = sw - mm_sz - 14.0;
    let mm_y = 58.0;
    draw_rectangle(mm_x + 4.0, mm_y + 4.0, mm_sz, mm_sz + 30.0, Color::new(0.0, 0.0, 0.0, 0.42));
    draw_ptg_stone_plate(
        pak,
        assets,
        mm_x,
        mm_y,
        mm_sz,
        mm_sz,
        "images/menu/ingame/Game-overlay.tc",
        Color::new(0.68, 0.66, 0.59, 1.0),
    );
    draw_ptg_recessed_well(mm_x + 5.0, mm_y + 5.0, mm_sz - 10.0, mm_sz - 10.0, Color::new(0.07, 0.08, 0.06, 0.98));
    for (rx_, ry_) in [(mm_x + 3.5, mm_y + 3.5), (mm_x + mm_sz - 3.5, mm_y + 3.5), (mm_x + 3.5, mm_y + mm_sz - 3.5), (mm_x + mm_sz - 3.5, mm_y + mm_sz - 3.5)] {
        skin::rivet(rx_, ry_, 2.2);
    }
    let map_w = (world.level.max_x as f32 - world.level.min_x as f32).max(1.0);
    let map_h = (world.level.max_y as f32 - world.level.min_y as f32).max(1.0);
    let inner_sz = mm_sz - 12.0;
    let map_aspect = map_w / map_h;
    let (im_w, im_h) = if map_aspect >= 1.0 {
        (inner_sz, inner_sz / map_aspect)
    } else {
        (inner_sz * map_aspect, inner_sz)
    };
    let im_x = mm_x + 6.0 + (inner_sz - im_w) * 0.5;
    let im_y = mm_y + 6.0 + (inner_sz - im_h) * 0.5;
    let to_mm = |wx: f32, wy: f32| -> (f32, f32) {
        let nx = ((wx - world.level.min_x as f32) / map_w).clamp(0.0, 1.0);
        let ny = ((wy - world.level.min_y as f32) / map_h).clamp(0.0, 1.0);
        (im_x + nx * im_w, im_y + ny * im_h)
    };

    // Cached single-texture minimap & translucent FoW overlay (updated ONLY when Fog of War changes!)
    const MM_RES: usize = 128;
    if assets.minimap_tex.is_none() || assets.fow_mask_tex.is_none() || assets.minimap_version != world.fow_version {
        let mut rgba = vec![0u8; MM_RES * MM_RES * 4];
        let mut fow_rgba = vec![0u8; MM_RES * MM_RES * 4];
        for py in 0..MM_RES {
            let gy = (py * world.nav_h / MM_RES).min(world.nav_h.saturating_sub(1));
            let wy_f = world.level.min_y as f32 + ((py as f32 + 0.5) / MM_RES as f32) * map_h;
            let fy = (((wy_f - world.level.min_y as f32) / world.fow_cell) as usize)
                .min(world.fow_h.saturating_sub(1));
            for px in 0..MM_RES {
                let gx = (px * world.nav_w / MM_RES).min(world.nav_w.saturating_sub(1));
                let cell = world.nav_grid[gy * world.nav_w + gx];
                let wx_f = world.level.min_x as f32 + ((px as f32 + 0.5) / MM_RES as f32) * map_w;
                let fx = (((wx_f - world.level.min_x as f32) / world.fow_cell) as usize)
                    .min(world.fow_w.saturating_sub(1));
                let fidx = fy * world.fow_w + fx;
                let vis = world.fow_visible[fidx];
                let exp = world.fow_explored[fidx];
                let [r, g, b, a]: [u8; 4] = if cell.walkable {
                    if vis {
                        if cell.is_trench { [142, 116, 66, 245] } else { [82, 114, 64, 245] }
                    } else if exp {
                        [46, 62, 40, 232]
                    } else {
                        [24, 32, 24, 220]
                    }
                } else if exp {
                    [20, 34, 48, 232]
                } else {
                    [13, 18, 26, 220]
                };
                let o = (py * MM_RES + px) * 4;
                rgba[o] = r;
                rgba[o + 1] = g;
                rgba[o + 2] = b;
                rgba[o + 3] = a;

                let fow_a: u8 = if vis { 0 } else if exp { 92 } else { 172 };
                fow_rgba[o] = 8;
                fow_rgba[o + 1] = 11;
                fow_rgba[o + 2] = 8;
                fow_rgba[o + 3] = fow_a;
            }
        }
        let img = Image { bytes: rgba, width: MM_RES as u16, height: MM_RES as u16 };
        if let Some(ref tex) = assets.minimap_tex {
            tex.update(&img);
        } else {
            let tex = Texture2D::from_image(&img);
            tex.set_filter(FilterMode::Nearest);
            assets.minimap_tex = Some(tex);
        }
        let fimg = Image { bytes: fow_rgba, width: MM_RES as u16, height: MM_RES as u16 };
        if let Some(ref tex) = assets.fow_mask_tex {
            tex.update(&fimg);
        } else {
            let tex = Texture2D::from_image(&fimg);
            tex.set_filter(FilterMode::Linear);
            assets.fow_mask_tex = Some(tex);
        }
        assets.minimap_version = world.fow_version;
    }

    draw_rectangle(mm_x + 6.0, mm_y + 6.0, inner_sz, inner_sz, Color::new(0.05, 0.06, 0.05, 1.0));
    let official_mm = db
        .ingame_levelmaps
        .get(&world.level.filename.to_ascii_lowercase())
        .and_then(|(p, ch)| assets.get_ui_hd_cropped(pak, p, *ch));
    if let Some(ref btex) = official_mm {
        draw_texture_ex(
            btex,
            im_x,
            im_y,
            WHITE,
            DrawTextureParams {
                dest_size: Some(vec2(im_w, im_h)),
                ..Default::default()
            },
        );
        if let Some(ref ftex) = assets.fow_mask_tex {
            draw_texture_ex(
                ftex,
                im_x,
                im_y,
                WHITE,
                DrawTextureParams {
                    dest_size: Some(vec2(im_w, im_h)),
                    ..Default::default()
                },
            );
        }
    } else if let Some(ref mtex) = assets.minimap_tex {
        draw_texture_ex(
            mtex,
            im_x,
            im_y,
            WHITE,
            DrawTextureParams {
                dest_size: Some(vec2(im_w, im_h)),
                ..Default::default()
            },
        );
    }
    draw_rectangle_lines(im_x, im_y, im_w, im_h, 1.2, COL_BORDER);

    // Draw Sector Hotspots, Mission Objectives & Extraction Zone on minimap
    for hs in &world.hotspots {
        let (hx, hy) = to_mm(hs.x, hs.y);
        let c = match hs.owner {
            Some(Faction::Allies) => Color::new(0.32, 0.76, 1.0, 1.0),
            Some(Faction::Axis) => Color::new(1.0, 0.35, 0.25, 1.0),
            None => COL_GOLD,
        };
        draw_rectangle_lines(hx - 4.0, hy - 4.0, 8.0, 8.0, 1.6, c);
    }
    for p in &world.props {
        if (p.is_objective || p.is_protect_objective) && !p.destroyed {
            let (ox, oy) = to_mm(p.x, p.y);
            let col = if p.is_protect_objective {
                Color::new(0.30, 0.85, 1.0, 1.0)
            } else {
                COL_GOLD
            };
            draw_rectangle(ox - 3.5, oy - 3.5, 7.0, 7.0, col);
        }
    }
    if let Some((x0, y0, x1, y1)) = world.extraction_zone {
        let (ex0, ey0) = to_mm(x0, y0);
        let (ex1, ey1) = to_mm(x1, y1);
        draw_rectangle_lines(
            ex0,
            ey0,
            (ex1 - ex0).max(8.0),
            (ey1 - ey0).max(8.0),
            1.8,
            Color::new(0.32, 0.98, 0.46, 0.95),
        );
    }

    let viewer = world.view_faction();
    for (i, u) in world.units.iter().enumerate() {
        if !u.alive || u.mounted_in.is_some() || (u.faction != viewer && !u.spotted) {
            continue;
        }
        let (bx, by) = to_mm(u.x, u.y);
        let c = if world.selected_unit == Some(i) {
            WHITE
        } else if u.is_vehicle && u.passengers.is_empty() {
            Color::new(0.62, 0.64, 0.62, 0.9)
        } else if u.faction == Faction::Allies {
            if u.is_ai_controlled {
                COL_GOLD // Friendly Allied NPC (yellow per id_0123!)
            } else {
                Color::new(0.28, 0.72, 1.0, 1.0) // Player squad (blue per id_0123!)
            }
        } else {
            Color::new(1.0, 0.25, 0.2, 1.0)
        };
        draw_circle(bx, by, if u.is_vehicle { 4.2 } else { 3.0 }, c);
    }
    let tl = cam.screen_to_world(0.0, 46.0);
    let br = cam.screen_to_world(sw, sh - 168.0);
    let (vx0, vy0) = to_mm(tl.x, tl.y);
    let (vx1, vy1) = to_mm(br.x, br.y);
    draw_rectangle_lines(vx0, vy0, (vx1 - vx0).max(8.0), (vy1 - vy0).max(6.0), 1.5, WHITE);

    let in_minimap = mx >= mm_x && mx <= mm_x + mm_sz && my >= mm_y && my <= mm_y + mm_sz + 30.0;
    if ptg_hud_button(
        pak,
        assets,
        mm_x,
        mm_y + mm_sz + 2.0,
        mm_sz,
        26.0,
        loc(db.language, "battle_map"),
        false,
        false,
        false,
    ) {
        act = HudAction::ToggleBigMap;
    }
    if !overlay_active && mx >= im_x && mx <= im_x + im_w && my >= im_y && my <= im_y + im_h && is_mouse_button_down(MouseButton::Left) {
        let nx = ((mx - im_x) / im_w).clamp(0.0, 1.0);
        let ny = ((my - im_y) / im_h).clamp(0.0, 1.0);
        cam.x = world.level.min_x as f32 + nx * map_w;
        cam.y = world.level.min_y as f32 + ny * map_h;
        cam.clamp_to_bounds(
            world.level.min_x as f32,
            world.level.min_y as f32,
            world.level.max_x as f32,
            world.level.max_y as f32,
        );
    }

    // 3) Combat Log (hidden while Target Lock is active so it NEVER draws on top of the Target Lock card / -AP arrow!)
    let hud_h = 166.0;
    let hud_y = sh - hud_h;
    let mut in_combat_log = false;
    if !world.combat_log.is_empty() && !target_lock_active {
        let log_w = (sw * 0.32).clamp(360.0, 520.0);
        let log_h = world.combat_log.len() as f32 * 20.0 + 10.0;
        let log_y = hud_y - log_h - 8.0;
        in_combat_log = mx >= 12.0 && mx <= 12.0 + log_w && my >= log_y && my <= log_y + log_h;
        // Translucent field-radio log: dark glass with a brass edge, newest line brightest.
        skin::hgrad(12.0, log_y, log_w, log_h, Color::new(0.04, 0.05, 0.04, 0.82), Color::new(0.04, 0.05, 0.04, 0.30));
        draw_rectangle(12.0, log_y, 3.0, log_h, Color::new(0.82, 0.68, 0.36, 0.85));
        draw_line(15.0, log_y + 0.5, 12.0 + log_w * 0.8, log_y + 0.5, 1.0, Color::new(0.82, 0.68, 0.36, 0.35));
        let n_log = world.combat_log.len();
        for (li, msg) in world.combat_log.iter().enumerate() {
            let age = (n_log - 1 - li) as f32;
            let a = (1.0 - age * 0.18).clamp(0.45, 1.0);
            let ly = log_y + 18.0 + li as f32 * 20.0;
            draw_poly(24.0, ly - 4.5, 4, 2.6, 45.0, Color::new(0.90, 0.74, 0.36, a));
            draw_text_shadow_fit(assets, msg, 32.0, ly, log_w - 28.0, 14, 11, false, Color::new(COL_TEXT.r, COL_TEXT.g, COL_TEXT.b, a));
        }
    }

    // 4) Authentic Pathway to Glory Bottom Tactical Control Deck (166px tall!)
    //    Single unified cast-stone `Game-overlay.tc` (or riveted `Game-car-overlay.tc` when controlling a vehicle!)
    let sel_is_vehicle = world
        .selected_unit
        .and_then(|si| world.units.get(si))
        .map(|u| u.is_vehicle)
        .unwrap_or(false);
    let chassis_tex = if sel_is_vehicle {
        "images/menu/ingame/Game-car-overlay.tc"
    } else {
        "images/menu/ingame/Game-overlay.tc"
    };
    draw_ptg_stone_plate(
        pak,
        assets,
        0.0,
        hud_y,
        sw,
        hud_h,
        chassis_tex,
        Color::new(0.56, 0.54, 0.47, 1.0),
    );
    // Shadow cast up onto the battlefield, bright top lip and a riveted steel seam.
    skin::vgrad(0.0, hud_y - 12.0, sw, 12.0, Color::new(0.0, 0.0, 0.0, 0.0), Color::new(0.0, 0.0, 0.0, 0.42));
    draw_line(0.0, hud_y + 0.5, sw, hud_y + 0.5, 1.0, Color::new(0.03, 0.03, 0.02, 0.95));
    draw_line(0.0, hud_y + 1.5, sw, hud_y + 1.5, 1.5, Color::new(0.92, 0.88, 0.74, 0.55));
    skin::vgrad(0.0, hud_y + 2.0, sw, hud_h - 2.0, Color::new(1.0, 0.96, 0.85, 0.05), Color::new(0.0, 0.0, 0.0, 0.22));

    let left_w = (sw * 0.28).clamp(316.0, 480.0);
    let right_w = (sw * 0.22).clamp(242.0, 396.0);
    let cx = left_w + 16.0;
    let cw = (sw - left_w - right_w - 32.0).max(260.0);
    let rx = cx + cw + 8.0;

    // 4A) Bottom-Left: Exact `gameoverlay-help.tc` Unit Dossier Plate (no double-stamped texture!)
    draw_ptg_recessed_well(8.0, hud_y + 7.0, left_w, hud_h - 14.0, Color::new(0.16, 0.16, 0.13, 0.72));
    if let Some(si) = world.selected_unit {
        if let Some(u) = world.units.get(si) {
            // [1] Soldier / Vehicle Vintage Portrait Card (completely unobstructed!)
            let px = 16.0;
            let py = hud_y + 15.0;
            let pw = 92.0;
            let ph = 136.0;
            if let Some(face) = assets.get_portrait(pak, &u.face_tc) {
                draw_portrait_framed(&face, px, py, pw, ph, Color::new(0.22, 0.21, 0.17, 1.0));
            }

            // [2] Dedicated Recessed Tall Rank Chevron Socket right beside portrait (exact `gameoverlay-help.tc` #2!)
            let rk_x = px + pw + 6.0;
            let rk_w = if u.is_vehicle { 0.0 } else { 26.0 };
            if !u.is_vehicle {
                draw_ptg_recessed_well(rk_x, py, rk_w, ph, Color::new(0.14, 0.13, 0.10, 0.94));
                let r_path = rank_chevron_tc(u.rank, u.faction);
                if let Some(rtex) = assets.get_ui_hd(pak, &r_path) {
                    let aspect = (rtex.width() / rtex.height().max(1.0)).clamp(0.25, 0.9);
                    let rw = (rk_w - 6.0).min(20.0);
                    let rh = (rw / aspect).min(ph - 12.0);
                    draw_texture_ex(
                        &rtex,
                        rk_x + (rk_w - rw) * 0.5,
                        py + 6.0,
                        WHITE,
                        DrawTextureParams {
                            dest_size: Some(vec2(rw, rh)),
                            ..Default::default()
                        },
                    );
                }
            }

            let tx = if u.is_vehicle { rk_x } else { rk_x + rk_w + 8.0 };
            let tw = (8.0 + left_w - tx - 10.0).max(120.0);

            // [11 · 10 · 9] Top Recessed Dark Stat Bar (exact `gameoverlay-help.tc` AP · HP · XP!)
            let stat_h = 34.0;
            draw_ptg_recessed_well(tx, py, tw, stat_h, Color::new(0.11, 0.11, 0.09, 0.95));
            let third = tw / 3.0;
            // #11 AP (Green Arrow)
            if !draw_orig_icon(pak, assets, "sprites/icons/icon_actionp.tc", tx + 12.0, py + 13.0, 15.0) {
                draw_ptg_icon_ap(tx + 12.0, py + 13.0);
            }
            draw_text_shadow_fit(
                assets,
                &format!("{}/{}", u.ap, u.max_ap),
                tx + 22.0,
                py + 19.0,
                third - 24.0,
                16,
                12,
                true,
                Color::new(0.95, 0.92, 0.62, 1.0),
            );
            let ap_f = (u.ap as f32 / u.max_ap.max(1) as f32).clamp(0.0, 1.0);
            skin::gauge(tx + 5.0, py + 26.0, third - 12.0, 4.0, ap_f, Color::new(0.46, 0.88, 0.34, 1.0), (u.max_ap.max(1) as u32).div_ceil(5));

            // #10 HP (Red Cross)
            let hp_x = tx + third;
            let hp_icon = if u.is_vehicle { "sprites/icons/icon_carhp.tc" } else { "sprites/icons/icon_health.tc" };
            if !draw_orig_icon(pak, assets, hp_icon, hp_x + 11.0, py + 13.0, 15.0) {
                draw_ptg_icon_hp(hp_x + 11.0, py + 13.0);
            }
            let hp_col = if u.bleeding {
                Color::new(1.0, 0.36, 0.28, 1.0)
            } else {
                WHITE
            };
            draw_text_shadow_fit(
                assets,
                &format!("{}", u.hp),
                hp_x + 21.0,
                py + 19.0,
                third - 23.0,
                16,
                12,
                true,
                hp_col,
            );
            let hp_f = (u.hp as f32 / u.max_hp.max(1) as f32).clamp(0.0, 1.0);
            skin::gauge(
                hp_x + 5.0,
                py + 26.0,
                third - 12.0,
                4.0,
                hp_f,
                if hp_f < 0.35 { Color::new(0.98, 0.30, 0.20, 1.0) } else { Color::new(0.84, 0.24, 0.18, 1.0) },
                4,
            );

            // #9 Experience / Kills Medal (exact `gameoverlay-help.tc` #9!)
            let xp_x = tx + third * 2.0;
            if !draw_orig_icon(pak, assets, "sprites/icons/icon_exp.tc", xp_x + 11.0, py + 13.0, 15.0) {
                draw_ptg_icon_xp(xp_x + 11.0, py + 13.0);
            }
            let xp_str = if u.aim_extra_ap > 0 {
                format!("+{}A", u.aim_extra_ap)
            } else if u.xp_earned > 0 {
                format!("+{}XP", u.xp_earned)
            } else {
                format!("{}K", u.kills)
            };
            draw_text_shadow_fit(
                assets,
                &xp_str,
                xp_x + 21.0,
                py + 19.0,
                third - 23.0,
                16,
                12,
                true,
                COL_GOLD,
            );
            let rank_lbl = if u.is_vehicle {
                format!("CREW {}/{}", u.passengers.len(), u.vehicle_capacity)
            } else {
                format!("RK {} • {}K", u.rank + 1, u.kills)
            };
            draw_text_fit(assets, &rank_lbl, xp_x + 4.0, py + 31.0, third - 8.0, 10, 9, false, COL_MUTED);

            // [3 · 4 · 5] Middle Identity Row: Soldier Name + Status | Flag (#4) + Branch (#5) in Recessed Sockets!
            let mid_y = py + stat_h + 6.0;
            let badge_sz = 26.0;
            let badges_w = if u.is_vehicle { badge_sz + 4.0 } else { badge_sz * 2.0 + 10.0 };
            draw_text_shadow_fit(assets, &u.name, tx + 2.0, mid_y + 18.0, (tw - badges_w - 6.0).max(60.0), 19, 13, true, WHITE);
            let status = if u.bleeding {
                loc(db.language, "bleeding_tag")
            } else if u.suppressed {
                loc(db.language, "pinned_tag")
            } else if u.can_overwatch(db) {
                loc(db.language, "overwatch_tag")
            } else {
                ""
            };
            let branch_disp = db.branch_display_name(&u.branch);
            draw_text_shadow_fit(
                assets,
                &format!("{}{}", branch_disp, status),
                tx + 2.0,
                mid_y + 37.0,
                (tw - badges_w - 6.0).max(60.0),
                13,
                10,
                true,
                if u.bleeding || u.suppressed {
                    Color::new(1.0, 0.45, 0.34, 1.0)
                } else {
                    COL_GOLD
                },
            );

            // #4 National Flag Socket (preserves authentic rectangular flag aspect ratio!)
            let fl_x = tx + tw - badges_w + 2.0;
            draw_ptg_recessed_well(fl_x, mid_y + 4.0, badge_sz, badge_sz, Color::new(0.10, 0.10, 0.08, 0.96));
            if let Some(flag) = assets.get_ui_hd(pak, &u.flag_tc) {
                let fw = badge_sz - 4.0;
                let fh = (fw * (flag.height() / flag.width().max(1.0))).clamp(12.0, badge_sz - 4.0);
                draw_texture_ex(
                    &flag,
                    fl_x + 2.0,
                    mid_y + 4.0 + (badge_sz - fh) * 0.5,
                    WHITE,
                    DrawTextureParams {
                        dest_size: Some(vec2(fw, fh)),
                        ..Default::default()
                    },
                );
            }
            // #5 Branch Insignia Socket
            if !u.is_vehicle {
                let br_x = fl_x + badge_sz + 5.0;
                draw_ptg_recessed_well(br_x, mid_y + 4.0, badge_sz, badge_sz, Color::new(0.10, 0.10, 0.08, 0.96));
                if let Some(btex) = assets.get_ui_hd(pak, branch_icon_tc(&u.branch)) {
                    draw_texture_ex(
                        &btex,
                        br_x + 2.0,
                        mid_y + 6.0,
                        WHITE,
                        DrawTextureParams {
                            dest_size: Some(vec2(badge_sz - 4.0, badge_sz - 4.0)),
                            ..Default::default()
                        },
                    );
                }
            }

            // Bottom Row: Authentic Stance / Vehicle Controls
            if u.faction == world.active_faction {
                let lang = db.language;
                let st_y = py + ph - 36.0;
                if u.is_vehicle {
                    let lbl = format!("{} ({}/{})", loc(lang, "hud_exit_veh"), u.passengers.len(), u.vehicle_capacity);
                    if ptg_hud_button(pak, assets, tx, st_y, tw, 36.0, &lbl, !u.passengers.is_empty(), false, false) {
                        act = HudAction::MountOrDismount;
                    }
                } else {
                    let near_veh = world.units.iter().any(|v| {
                        v.alive
                            && v.is_vehicle
                            && (v.passengers.is_empty() || v.faction == u.faction)
                            && v.passengers.len() < v.vehicle_capacity
                            && ((v.x - u.x).powi(2) + (v.y - u.y).powi(2)).sqrt() <= 72.0
                    });
                    let cols_s = if near_veh { 4 } else { 3 };
                    let sbw = (tw - 5.0 * (cols_s as f32 - 1.0)) / cols_s as f32;
                    let compact_st = sbw < 68.0;
                    let lbl_stand = if compact_st { "[Z]" } else { loc(lang, "hud_stand") };
                    let lbl_kneel = if compact_st { "[X]" } else { loc(lang, "hud_kneel") };
                    let lbl_prone = if compact_st { "[C]" } else { loc(lang, "hud_prone") };
                    let lbl_mount = if compact_st { "[E]" } else { loc(lang, "hud_mount") };
                    let _ = (lbl_stand, lbl_kneel, lbl_prone);
                    for (k, (stc, key)) in [(Stance::Stand, "Z"), (Stance::Crouch, "X"), (Stance::Prone, "C")].into_iter().enumerate() {
                        let bx_s = tx + (sbw + 5.0) * k as f32;
                        let on = u.stance == stc;
                        if ptg_hud_button(pak, assets, bx_s, st_y, sbw, 36.0, "", on, false, false) {
                            act = HudAction::SetStance(stc);
                        }
                        let gcol = if on { Color::new(1.0, 0.95, 0.74, 1.0) } else { Color::new(0.90, 0.88, 0.80, 0.92) };
                        skin::stance_glyph(bx_s + sbw * 0.5 + 1.0, st_y + 18.0, 26.0, k as u8, Color::new(0.0, 0.0, 0.0, 0.55));
                        skin::stance_glyph(bx_s + sbw * 0.5, st_y + 17.0, 26.0, k as u8, gcol);
                        draw_text_fit(assets, key, bx_s + 5.0, st_y + 13.0, 14.0, 11, 9, true, if on { COL_GOLD } else { COL_MUTED });
                    }
                    if near_veh
                        && ptg_hud_button(pak, assets, tx + (sbw + 5.0) * 3.0, st_y, sbw, 36.0, lbl_mount, true, false, false) {
                            act = HudAction::MountOrDismount;
                        }
                }
            }
        }
    }

    // 4B) Bottom-Center: Authentic Cast-Stone Tactical Orders & Restored `b_guns` Weapon Rack (no double-stamp!)
    draw_ptg_recessed_well(cx, hud_y + 7.0, cw, hud_h - 14.0, Color::new(0.16, 0.16, 0.13, 0.72));
    let by1 = hud_y + 14.0;
    let n_ord = 6;
    let ogap = 4.0;
    let obw = ((cw - 20.0 - ogap * (n_ord as f32 - 1.0)) / n_ord as f32).max(38.0);
    let lang = db.language;
    let orders: [(&str, bool, bool, HudAction); 6] = [
        (loc(lang, "hud_move"), action_mode == ActionMode::Move, false, HudAction::SetActionMode(ActionMode::Move)),
        (loc(lang, "hud_fire"), action_mode == ActionMode::Fire, false, HudAction::SetActionMode(ActionMode::Fire)),
        (loc(lang, "hud_watch"), action_mode == ActionMode::Watch, false, HudAction::SetActionMode(ActionMode::Watch)),
        (loc(lang, "hud_aim"), false, false, HudAction::CycleAimBonus),
        (loc(lang, "hud_reload"), false, false, HudAction::Reload),
        (loc(lang, "end_turn"), false, true, HudAction::EndTurn),
    ];
    for (oi, (lbl, on, danger, oact)) in orders.into_iter().enumerate() {
        let bx_o = cx + 10.0 + (obw + ogap) * oi as f32;
        if ptg_hud_button(pak, assets, bx_o, by1, obw, 34.0, "", on, danger, false) {
            act = oact;
        }
        // Icon + label centred as a pair (icon dropped when the button is too narrow).
        let icon_sz = 17.0;
        let show_icon = obw >= 92.0;
        let lab_w_max = obw - 10.0 - if show_icon { icon_sz + 6.0 } else { 0.0 };
        let tw_l = measure_ui(assets, lbl, true, 14).width.min(lab_w_max);
        let total = tw_l + if show_icon { icon_sz + 6.0 } else { 0.0 };
        let start = bx_o + (obw - total) * 0.5;
        let col = if on { Color::new(1.0, 0.97, 0.82, 1.0) } else { Color::new(0.95, 0.93, 0.87, 1.0) };
        let mut lx = start;
        if show_icon {
            skin::order_icon(oi as u8, start + icon_sz * 0.5 + 1.0, by1 + 18.0, icon_sz, Color::new(0.0, 0.0, 0.0, 0.6));
            skin::order_icon(oi as u8, start + icon_sz * 0.5, by1 + 17.0, icon_sz, if on { COL_GOLD } else { col });
            lx += icon_sz + 6.0;
        }
        let dims = measure_ui(assets, "Ag", true, 14);
        draw_text_shadow_fit(assets, lbl, lx, by1 + (34.0 + dims.offset_y * 0.72) * 0.5, lab_w_max, 14, 10, true, col);
    }

    // Recessed Weapon Rack displaying full-width restored `images/gear_pics/b_guns/*.tc` studio photos (exact `gameoverlay-help.tc` #8/#7/#6)!
    if let Some(si) = world.selected_unit {
        if let Some(u) = world.units.get(si) {
            let wy = hud_y + 54.0;
            let wh = 98.0;
            let n_w = u.weapons.len().clamp(1, 5);
            let wgap = 5.0;
            let slot_w = ((cw - 20.0 - wgap * (n_w as f32 - 1.0)) / n_w as f32).clamp(48.0, 210.0);
            for (wi, slot) in u.weapons.iter().take(5).enumerate() {
                let wx = cx + 10.0 + wi as f32 * (slot_w + wgap);
                let active = u.active_weapon == wi;
                let hov = !overlay_active && mx >= wx && mx <= wx + slot_w && my >= wy && my <= wy + wh;
                let well_bg = if active {
                    Color::new(0.24, 0.21, 0.12, 0.96)
                } else if hov {
                    Color::new(0.20, 0.19, 0.14, 0.95)
                } else {
                    Color::new(0.13, 0.13, 0.10, 0.95)
                };
                draw_ptg_recessed_well(wx, wy, slot_w, wh, well_bg);
                if active {
                    draw_rectangle_lines(wx, wy, slot_w, wh, 2.0, COL_GOLD);
                } else if hov {
                    draw_rectangle_lines(wx, wy, slot_w, wh, 1.5, Color::new(0.86, 0.80, 0.56, 0.9));
                }

                let (primary_tbl, fallback_tbl) = if u.faction == Faction::Allies {
                    (&db.weapons_allies, &db.weapons_axis)
                } else {
                    (&db.weapons_axis, &db.weapons_allies)
                };
                if let Some(wdef) = primary_tbl
                    .get(&slot.category)
                    .or_else(|| fallback_tbl.get(&slot.category))
                {
                    // Full-width studio weapon photograph across upper 54px of recessed slot!
                    let img_x = wx + 4.0;
                    let img_y = wy + 4.0;
                    let img_w = slot_w - 8.0;
                    let img_h = 54.0;
                    if let Some(ic) =
                        assets.get_weapon_icon(pak, &slot.category, u.faction, &wdef.icon_path)
                    {
                        draw_weapon_icon_framed(
                            &ic,
                            img_x,
                            img_y,
                            img_w,
                            img_h,
                            if active {
                                Color::new(0.86, 0.74, 0.34, 0.75)
                            } else {
                                Color::new(0.42, 0.40, 0.31, 0.55)
                            },
                        );
                    } else {
                        draw_ptg_recessed_well(img_x, img_y, img_w, img_h, Color::new(0.14, 0.14, 0.11, 0.94));
                    }
                    // Subtle hotkey pill [1..5] top-left & AP badge top-right
                    draw_text_shadow_fit(assets, &format!("[{}]", wi + 1), wx + 6.0, wy + 16.0, 26.0, 12, 10, true, COL_GOLD);
                    let ap_txt = format!("{}AP", wdef.min_ap);
                    let ap_dims = measure_ui(assets, &ap_txt, true, 12);
                    draw_text_shadow_fit(
                        assets,
                        &ap_txt,
                        wx + slot_w - ap_dims.width - 7.0,
                        wy + 16.0,
                        42.0,
                        12,
                        10,
                        true,
                        Color::new(0.92, 0.90, 0.78, 1.0),
                    );
                    draw_line(wx + 4.0, wy + 59.0, wx + slot_w - 4.0, wy + 59.0, 1.0, Color::new(0.55, 0.52, 0.40, 0.45));

                    // Weapon display name + Ammo readout (classic #7 counter style)
                    draw_text_shadow_fit(assets, &wdef.display_name, wx + 6.0, wy + 74.0, slot_w - 12.0, 13, 10, true, WHITE);
                    let (ammo_lbl, ammo_col) = if slot.category == "medikit" {
                        (loc(lang, "reusable_ap").to_string(), Color::new(0.45, 0.94, 0.48, 1.0))
                    } else if slot.mag_size > 1 {
                        if slot.mag == 0 && slot.ammo > 0 {
                            (format!("{} ({})", loc(lang, "empty_reload"), slot.ammo), Color::new(1.0, 0.45, 0.25, 1.0))
                        } else {
                            (format!("{}/{} | {}", slot.mag, slot.mag_size, slot.ammo), Color::new(0.88, 0.85, 0.70, 1.0))
                        }
                    } else {
                        (format!("{}: {}", loc(lang, "ammo_word"), slot.ammo), Color::new(0.88, 0.85, 0.70, 1.0))
                    };
                    let belt_cats = matches!(
                        slot.category.as_str(),
                        "rifle" | "submachinegun" | "sniperrifle" | "assaultrifle" | "lightmachinegun" | "heavymachinegun" | "pistol"
                    );
                    if belt_cats && slot.mag_size > 1 && !(slot.mag == 0 && slot.ammo > 0) {
                        // Original cartridge belt for the magazine, reserve count on the right.
                        let res_txt = format!("{}", slot.ammo);
                        let rw = measure_ui(assets, &res_txt, true, 12).width + 4.0;
                        let belt_w = (slot_w - 16.0 - rw).max(20.0);
                        draw_cartridges(wx + 6.0, wy + 80.0, belt_w, 13.0, slot.mag, slot.mag_size);
                        draw_text_shadow_fit(assets, &res_txt, wx + slot_w - rw - 4.0, wy + 92.0, rw + 2.0, 12, 10, true, ammo_col);
                    } else {
                        draw_text_shadow_fit(assets, &ammo_lbl, wx + 6.0, wy + 91.0, slot_w - 12.0, 12, 10, false, ammo_col);
                    }
                }
                // Fire-rate limit for this turn reached (weaponinfo column 3): dim the card and stamp it.
                let max_rate = primary_tbl
                    .get(&slot.category)
                    .or_else(|| fallback_tbl.get(&slot.category))
                    .filter(|w| !matches!(w.category.as_str(), "radio" | "medikit"))
                    .map(|w| w.max_fire_rate.max(1));
                if let Some(mr) = max_rate {
                    let used = u.rounds_fired.get(wi).copied().unwrap_or(0);
                    if used >= mr {
                        draw_rectangle(wx + 1.0, wy + 1.0, slot_w - 2.0, wh - 2.0, Color::new(0.03, 0.03, 0.02, 0.62));
                        let stamp = format!("LIMIT {}x/TURN", mr);
                        let red = Color::new(0.95, 0.40, 0.30, 0.95);
                        draw_rectangle_lines(wx + 10.0, wy + 26.0, slot_w - 20.0, 20.0, 1.5, red);
                        draw_text_centered_fit(assets, &stamp, wx + 10.0, wy + 26.0, slot_w - 20.0, 20.0, 12, 8, true, red);
                    }
                }
                if hov && is_mouse_button_pressed(MouseButton::Left) {
                    act = HudAction::SelectWeapon(wi);
                }
            }
        }
    }

    // 4C) Bottom-Right: Authentic Pathway to Glory Squad Quick-Select Strip (no double-stamp!)
    draw_ptg_recessed_well(rx, hud_y + 7.0, right_w, hud_h - 14.0, Color::new(0.16, 0.16, 0.13, 0.72));
    draw_ptg_recessed_well(rx + 8.0, hud_y + 13.0, right_w - 16.0, 21.0, Color::new(0.11, 0.11, 0.09, 0.90));
    draw_text_shadow_fit(assets, loc(lang, "squad_hdr"), rx + 14.0, hud_y + 28.0, right_w - 28.0, 13, 11, true, COL_GOLD);

    let fac_units: Vec<usize> = world
        .units
        .iter()
        .enumerate()
        .filter(|(_, u)| {
            u.faction == viewer
                && !u.is_ai_controlled
                && (!u.is_vehicle || !u.passengers.is_empty())
        })
        .map(|(i, _)| i)
        .collect();
    let cols = 2;
    let scw = (right_w - 22.0) / cols as f32;
    let sch = 26.0;
    for (idx, &ui) in fac_units.iter().take(8).enumerate() {
        let u = &world.units[ui];
        let col = idx % cols;
        let row = idx / cols;
        let ux = rx + 8.0 + col as f32 * (scw + 6.0);
        let uy = hud_y + 39.0 + row as f32 * (sch + 4.0);
        // Clicking a mounted `[VEH]` soldier selects their manned vehicle (keeps vehicles selectable on 8-soldier missions!)
        let target_sel = u.mounted_in.unwrap_or(ui);
        let sel = world.selected_unit == Some(target_sel);
        if ptg_hud_button(pak, assets, ux, uy, scw, sch, "", sel, !u.alive, true) && u.alive && !overlay_active {
            act = HudAction::SelectUnit(target_sel);
        }
        // Dog-tag row: tiny portrait, surname, AP count and a hairline HP gauge.
        let ps = sch - 6.0;
        let (pxx, pyy) = (ux + 13.0, uy + 3.0);
        if let Some(face) = assets.get_portrait(pak, &u.face_tc) {
            let (tw_, th_) = (face.width().max(1.0), face.height().max(1.0));
            let side = tw_.min(th_);
            draw_rectangle(pxx - 1.0, pyy - 1.0, ps + 2.0, ps + 2.0, Color::new(0.02, 0.02, 0.015, 0.9));
            draw_texture_ex(&face, pxx, pyy, if u.alive { WHITE } else { Color::new(0.45, 0.35, 0.33, 1.0) }, DrawTextureParams {
                dest_size: Some(vec2(ps, ps)),
                source: Some(Rect::new((tw_ - side) * 0.5, (th_ - side) * 0.15, side, side)),
                ..Default::default()
            });
        }
        let short = u.name.rsplit(' ').next().unwrap_or(&u.name).to_string();
        let ap_show = if let Some(vi) = u.mounted_in { world.units.get(vi).map(|v| v.ap).unwrap_or(0) } else { u.ap };
        let ap_txt = if !u.alive { "KIA".to_string() } else if u.mounted_in.is_some() { format!("V{}", ap_show) } else { format!("{}", ap_show) };
        let apw = measure_ui(assets, &ap_txt, true, 12).width;
        let name_x = pxx + ps + 5.0;
        let txt_col = if sel { Color::new(1.0, 0.97, 0.82, 1.0) } else if u.alive { Color::new(0.95, 0.93, 0.87, 1.0) } else { Color::new(0.95, 0.62, 0.55, 1.0) };
        draw_text_shadow_fit(assets, &short, name_x, uy + sch * 0.5 + 3.0, (ux + scw - name_x - apw - 8.0).max(20.0), 13, 9, true, txt_col);
        draw_text_shadow_fit(assets, &ap_txt, ux + scw - apw - 5.0, uy + sch * 0.5 + 3.0, apw + 2.0, 12, 9, true, COL_GOLD);
        if u.alive {
            let hf = (u.hp as f32 / u.max_hp.max(1) as f32).clamp(0.0, 1.0);
            skin::gauge(name_x, uy + sch - 5.0, ux + scw - name_x - 5.0, 1.5, hf, Color::new(0.82, 0.26, 0.20, 0.95), 0);
        }
        // Live tactical readiness pip on left edge of each squad plate
        let pip_ap = u.mounted_in.and_then(|vi| world.units.get(vi)).map(|v| v.ap).unwrap_or(u.ap);
        let pip_col = if !u.alive || u.bleeding {
            Color::new(0.95, 0.25, 0.20, 1.0)
        } else if pip_ap >= 6 {
            Color::new(0.38, 0.92, 0.36, 1.0)
        } else if pip_ap > 0 {
            COL_GOLD
        } else {
            Color::new(0.45, 0.45, 0.42, 0.9)
        };
        draw_circle(ux + 6.5, uy + sch * 0.5, 3.2, Color::new(0.0, 0.0, 0.0, 0.7));
        draw_circle(ux + 6.5, uy + sch * 0.5, 2.5, pip_col);
        draw_circle(ux + 5.8, uy + sch * 0.5 - 0.8, 0.9, Color::new(1.0, 1.0, 1.0, 0.6));
    }

    // 4D) Authentic 7-frame animated `images/menu/LoadIndicator.tc` badge during AI turns!
    let is_ai_acting = world.outcome == BattleOutcome::Ongoing
        && (world.allied_ai_phase
            || (world.mode != GameMode::Hotseat2P && world.active_faction != world.player_faction));
    if is_ai_acting && !overlay_active {
        let bw = 228.0;
        let bh = 44.0;
        let bx = (sw - bw) * 0.5;
        // Drop smoothly below Center Turn Banner or BootCamp HQ Radio Bar so they NEVER overlap!
        let by = if world.banner_timer > 0.0 || world.bootcamp_tip.is_some() {
            126.0
        } else {
            54.0
        };
        draw_ptg_recessed_well(bx, by, bw, bh, Color::new(0.08, 0.09, 0.07, 0.92));
        draw_rectangle_lines(bx, by, bw, bh, 1.5, COL_GOLD);
        if let Some(spr) = assets.get_sprite(pak, "images/menu/LoadIndicator.tc") {
            if !spr.frames.is_empty() {
                let fi = ((get_time() * 9.0) as usize) % spr.frames.len();
                let tex = &spr.frames[fi];
                let lh = 32.0;
                let lw = lh * (spr.orig_w / spr.orig_h.max(1.0));
                draw_texture_ex(
                    tex,
                    bx + 10.0,
                    by + (bh - lh) * 0.5,
                    WHITE,
                    DrawTextureParams {
                        dest_size: Some(vec2(lw, lh)),
                        ..Default::default()
                    },
                );
            }
        }
        draw_text_shadow_fit(
            assets,
            loc(lang, "ai_thinking"),
            bx + 56.0,
            by + 28.0,
            bw - 66.0,
            16,
            12,
            true,
            COL_GOLD,
        );
    }

    // 5) Center Dramatic Banner (Authentic weathered `Header2.tc` military banner!)
    if world.banner_timer > 0.0 && !world.banner_text.is_empty() {
        let bw = 540.0;
        let bh = 54.0;
        let bx = (sw - bw) * 0.5;
        let by = 64.0;
        let a = (world.banner_timer.min(0.6) / 0.6).clamp(0.0, 1.0);
        // Torn `Header2.tc` concrete strip with a dark glaze, brass rules and the side's flag.
        skin::concrete_plate(Shape::Torn, bx, by, bw, bh + 6.0, Color::new(0.74, 0.71, 0.62, a), true);
        skin::vgrad(bx + 3.0, by + 3.0, bw - 6.0, bh - 4.0, Color::new(0.06, 0.06, 0.05, 0.62 * a), Color::new(0.10, 0.09, 0.07, 0.40 * a));
        let gold = Color::new(0.92, 0.78, 0.40, 0.9 * a);
        draw_line(bx + 70.0, by + 7.5, bx + bw - 70.0, by + 7.5, 1.0, gold);
        draw_line(bx + 70.0, by + bh - 6.5, bx + bw - 70.0, by + bh - 6.5, 1.0, gold);
        let flag_tc = if world.active_faction == Faction::Allies { "images/flags/Flag-us.tc" } else { "images/flags/Flag-ger.tc" };
        if let Some(ftex) = assets.get_ui_hd(pak, flag_tc) {
            for fx in [bx + 22.0, bx + bw - 22.0 - 34.0] {
                draw_rectangle(fx - 1.0, by + bh * 0.5 - 12.0, 36.0, 24.0, Color::new(0.0, 0.0, 0.0, 0.6 * a));
                draw_texture_ex(&ftex, fx, by + bh * 0.5 - 11.0, Color::new(1.0, 1.0, 1.0, a), DrawTextureParams {
                    dest_size: Some(vec2(34.0, 22.0)),
                    ..Default::default()
                });
            }
        }
        draw_text_centered_fit(
            assets,
            &world.banner_text,
            bx + 1.0,
            by + 1.0,
            bw,
            bh,
            24,
            15,
            true,
            Color::new(0.03, 0.03, 0.02, 0.9 * a),
        );
        draw_text_centered_fit(
            assets,
            &world.banner_text,
            bx,
            by,
            bw,
            bh,
            24,
            15,
            true,
            Color::new(1.0, 0.95, 0.78, a),
        );
    }

    // 5B) Authentic BootCamp Tactical Intel Bar (`2line-over-badge.tc` radio dispatch!)
    if world.banner_timer <= 0.0 {
        if let Some((ref hdr, ref body, timer)) = world.bootcamp_tip {
            let bw = (sw * 0.48).clamp(440.0, 680.0);
            let bh = 56.0;
            let bx = (sw - bw) * 0.5;
            let by = 56.0;
            let a = (timer.min(0.8) / 0.8).clamp(0.0, 1.0);
            draw_ptg_stone_plate(
                pak,
                assets,
                bx,
                by,
                bw,
                bh,
                "images/menu/2line-over-badge.tc",
                Color::new(0.68, 0.65, 0.56, a),
            );
            draw_rectangle(bx + 4.0, by + 4.0, bw - 8.0, bh - 8.0, Color::new(0.08, 0.09, 0.07, 0.76 * a));
            draw_text_shadow_fit(
                assets,
                &format!("HQ RADIO — {}", hdr),
                bx + 14.0,
                by + 20.0,
                bw - 28.0,
                14,
                11,
                true,
                Color::new(0.95, 0.82, 0.38, a),
            );
            draw_text_shadow_fit(
                assets,
                body,
                bx + 14.0,
                by + 41.0,
                bw - 28.0,
                13,
                10,
                false,
                Color::new(0.94, 0.93, 0.88, a),
            );
        }
    }

    // 6) Victory / Defeat Modal Debrief Screen (Promotions, Newly Awarded Medals, Official Mission Score & Single-Mission Kills/XP!)
    if let BattleOutcome::Victory(winner) = world.outcome {
        set_ui_hover_suppressed(false);
        act = HudAction::None; // Prevent click-through from underlying HUD buttons!
        draw_rectangle(0.0, 0.0, sw, sh, Color::new(0.03, 0.04, 0.03, 0.78));
        let lang = db.language;
        let mw = (sw - 80.0).clamp(640.0, 820.0);
        let mh = (sh - 80.0).clamp(450.0, 520.0);
        let mx0 = (sw - mw) * 0.5;
        let my0 = (sh - mh) * 0.5;
        draw_panel(mx0, my0, mw, mh);

        let player_won = winner == world.player_faction || world.mode == GameMode::Hotseat2P;
        let headline = match world.mode {
            GameMode::Hotseat2P => format!("{} — {}", winner.label(), loc(lang, "victory_hdr")),
            _ if player_won => loc(lang, "victory_hdr").to_string(),
            _ => loc(lang, "defeat_hdr").to_string(),
        };
        draw_ptg_header(pak, assets, mx0 + 20.0, my0 + 14.0, mw - 40.0, 48.0, &headline);
        let time_lbl = db
            .level_times
            .get(&world.level.filename.to_ascii_lowercase())
            .map(|s| s.as_str())
            .unwrap_or(&world.level.filename);
        // Summary tiles: operation, turns, enemy casualties and score.
        let lost_col = Color::new(0.92, 0.36, 0.32, 1.0);
        let won_col = Color::new(0.52, 0.92, 0.46, 1.0);
        let accent = if player_won { won_col } else { lost_col };
        draw_rectangle(mx0 + 22.0, my0 + 64.0, mw - 44.0, 2.0, Color::new(accent.r, accent.g, accent.b, 0.85));
        let kills_total: u32 = match debrief {
            Some(d) => d.soldiers.iter().map(|e| e.mission_kills).sum(),
            None => world.units.iter().filter(|u| u.faction == world.player_faction).map(|u| u.kills).sum(),
        };
        let tiles: Vec<(&str, String)> = vec![
            ("OPERATION", time_lbl.to_string()),
            (loc(lang, "turn_word"), format!("{}", world.turn_number)),
            ("ENEMY KIA", format!("{}", kills_total)),
            ("SCORE", debrief.map(|d| format!("{}", d.mission_score)).unwrap_or_else(|| "-".into())),
        ];
        let tile_y = my0 + 74.0;
        let tile_h = 50.0;
        let gap = 8.0;
        let widths = [0.40f32, 0.16, 0.20, 0.24];
        let avail = mw - 44.0 - gap * 3.0;
        let mut tx0 = mx0 + 22.0;
        for (ti, (lbl, val)) in tiles.iter().enumerate() {
            let tw0 = avail * widths[ti];
            skin::inset_well(tx0, tile_y, tw0, tile_h, Color::new(0.08, 0.08, 0.06, 0.95));
            draw_text_fit(assets, lbl, tx0 + 10.0, tile_y + 16.0, tw0 - 20.0, 11, 9, true, COL_MUTED);
            let vcol = if ti == 3 { COL_GOLD } else { WHITE };
            draw_text_shadow_fit(assets, val, tx0 + 10.0, tile_y + 40.0, tw0 - 20.0, if ti == 0 { 17 } else { 22 }, 11, true, vcol);
            tx0 += tw0 + gap;
        }

        // Per-soldier service record rows.
        let rows_y = tile_y + tile_h + 14.0;
        let row_h = 34.0;
        let row_gap = 4.0;
        let rx0 = mx0 + 22.0;
        let rw0 = mw - 44.0;
        // Column headers.
        let col_kills = rx0 + rw0 * 0.58;
        let col_veh = rx0 + rw0 * 0.66;
        let col_xp = rx0 + rw0 * 0.74;
        let col_med = rx0 + rw0 * 0.84;
        for (cx_, t) in [(col_kills, "KILLS"), (col_veh, "VEH."), (col_xp, "XP"), (col_med, "AWARDS")] {
            draw_text_fit(assets, t, cx_, rows_y - 3.0, 70.0, 10, 9, true, COL_MUTED);
        }
        struct Row {
            name: String,
            branch: String,
            alive: bool,
            kills: u32,
            devs: u32,
            xp: u32,
            rank: u8,
            promoted: bool,
            medals: Vec<String>,
            face: Option<String>,
        }
        let face_for = |nm: &str| {
            world
                .units
                .iter()
                .find(|u| {
                    // Debrief names carry the (possibly new) rank prefix: compare without it.
                    let strip = |x: &str| x.split_once(". ").map(|p| p.1.to_string()).unwrap_or_else(|| x.to_string());
                    !u.is_vehicle && !u.name.is_empty() && strip(nm) == strip(&u.name)
                })
                .map(|u| u.face_tc.clone())
        };
        let rows: Vec<Row> = if let Some(dsum) = debrief {
            dsum.soldiers
                .iter()
                .take(8)
                .map(|e| Row {
                    name: e.name.clone(),
                    branch: db.branch_display_name(&e.branch).to_string(),
                    alive: e.alive,
                    kills: e.mission_kills,
                    devs: e.mission_devices,
                    xp: e.xp_gained,
                    rank: e.new_rank,
                    promoted: e.new_rank > e.old_rank,
                    medals: e.new_medals.clone(),
                    face: face_for(&e.name),
                })
                .collect()
        } else {
            let debrief_fac = if world.mode == GameMode::Hotseat2P { winner } else { world.player_faction };
            world
                .units
                .iter()
                .filter(|u| u.faction == debrief_fac && !u.is_vehicle && !u.is_ai_controlled)
                .take(8)
                .map(|u| Row {
                    name: u.name.clone(),
                    branch: db.branch_display_name(&u.branch).to_string(),
                    alive: u.alive,
                    kills: u.kills,
                    devs: u.devices_destroyed,
                    xp: u.xp_earned,
                    rank: u.rank,
                    promoted: false,
                    medals: Vec::new(),
                    face: Some(u.face_tc.clone()),
                })
                .collect()
        };
        let row_fac = if world.mode == GameMode::Hotseat2P { winner } else { world.player_faction };
        for (ri, r) in rows.iter().enumerate() {
            let ry = rows_y + 4.0 + ri as f32 * (row_h + row_gap);
            skin::inset_well(rx0, ry, rw0, row_h, if r.promoted { Color::new(0.16, 0.13, 0.06, 0.95) } else { Color::new(0.09, 0.09, 0.07, 0.92) });
            // Status spine.
            draw_rectangle(rx0 + 1.0, ry + 1.0, 3.0, row_h - 2.0, if r.alive { won_col } else { lost_col });
            // Portrait thumbnail.
            let ps = row_h - 6.0;
            let px0 = rx0 + 8.0;
            if let Some(face) = r.face.as_deref().and_then(|f| assets.get_portrait(pak, f)) {
                let (fw, fh) = (face.width().max(1.0), face.height().max(1.0));
                let side = fw.min(fh);
                draw_rectangle(px0 - 1.0, ry + 2.0, ps + 2.0, ps + 2.0, Color::new(0.80, 0.77, 0.70, 0.9));
                draw_texture_ex(&face, px0, ry + 3.0, if r.alive { WHITE } else { Color::new(0.55, 0.45, 0.42, 1.0) }, DrawTextureParams {
                    dest_size: Some(vec2(ps, ps)),
                    source: Some(Rect::new((fw - side) * 0.5, (fh - side) * 0.15, side, side)),
                    ..Default::default()
                });
            }
            // Rank chevron.
            let ch_x = px0 + ps + 6.0;
            if let Some(rt) = assets.get_ui_hd(pak, &rank_chevron_tc(r.rank, row_fac)) {
                let asp = (rt.width() / rt.height().max(1.0)).clamp(0.25, 0.9);
                let chh = row_h - 8.0;
                draw_texture_ex(&rt, ch_x, ry + 4.0, WHITE, DrawTextureParams { dest_size: Some(vec2(chh * asp, chh)), ..Default::default() });
            }
            let name_x = ch_x + 18.0;
            let name_w = col_kills - name_x - 92.0;
            draw_text_shadow_fit(assets, &r.name, name_x, ry + 15.0, name_w, 14, 10, true, if r.alive { WHITE } else { lost_col });
            draw_text_fit(assets, &r.branch, name_x, ry + 29.0, name_w, 11, 9, false, COL_GOLD);
            // Status stamp (rotated-looking boxed word).
            let st = if r.alive { loc(lang, "survived") } else { "KIA" };
            let st_col = if r.alive { won_col } else { lost_col };
            let sx0 = col_kills - 86.0;
            draw_rectangle_lines(sx0, ry + 8.0, 76.0, 18.0, 1.5, Color::new(st_col.r, st_col.g, st_col.b, 0.85));
            draw_text_centered_fit(assets, st, sx0, ry + 8.0, 76.0, 18.0, 11, 8, true, st_col);
            draw_text_shadow_fit(assets, &format!("{}", r.kills), col_kills + 4.0, ry + 23.0, 40.0, 16, 11, true, WHITE);
            draw_text_shadow_fit(assets, &format!("{}", r.devs), col_veh + 4.0, ry + 23.0, 40.0, 16, 11, true, WHITE);
            draw_text_shadow_fit(assets, &format!("+{}", r.xp), col_xp, ry + 23.0, 60.0, 15, 10, true, COL_GOLD);
            let mut mx_ = col_med;
            if r.promoted {
                skin::concrete_plate(Shape::SoftRight, mx_, ry + 8.0, 78.0, 18.0, Color::new(0.98, 0.82, 0.38, 1.0), false);
                draw_text_centered_fit(assets, "PROMOTED", mx_ + 4.0, ry + 8.0, 74.0, 18.0, 10, 8, true, Color::new(0.16, 0.10, 0.02, 1.0));
                mx_ += 84.0;
            }
            for med in r.medals.iter().take(3) {
                if let Some(mtex) = assets.get_ui_hd(pak, medal_icon_tc(med)) {
                    draw_texture_ex(&mtex, mx_, ry + 4.0, WHITE, DrawTextureParams { dest_size: Some(vec2(14.0, 26.0)), ..Default::default() });
                    mx_ += 18.0;
                }
            }
        }

        if let GameMode::Campaign(mi) = world.mode {
            if player_won {
                let is_final = mi + 1 >= db.sp_missions.len();
                let btn_lbl = if is_final {
                    loc(lang, "watch_ending")
                } else {
                    loc(lang, "next_mission")
                };
                if ptg_soft_key_button(
                    pak,
                    assets,
                    true,
                    mx0 + mw - 290.0,
                    my0 + mh - 66.0,
                    262.0,
                    48.0,
                    btn_lbl,
                    true,
                ) || is_key_pressed(KeyCode::Enter)
                {
                    act = HudAction::NextCampaignMission;
                }
            }
        }
        if ptg_soft_key_button(
            pak,
            assets,
            false,
            mx0 + 28.0,
            my0 + mh - 66.0,
            230.0,
            48.0,
            loc(lang, "return_hq"),
            false,
        ) || is_key_pressed(KeyCode::Escape)
        {
            act = HudAction::ExitBattle;
        }
        return (act, true);
    }

    set_ui_hover_suppressed(false);
    let mouse_in_hud = overlay_active || my <= 48.0 || my >= hud_y || in_minimap || in_combat_log;
    (if overlay_active { HudAction::None } else { act }, mouse_in_hud)
}

/// Authentic Pathway to Glory Full Battle Map overlay (`id_0122` / `[B]` key):
/// crops the 26 official aerial tactical maps (`images/level_maps/ingame/*.tc`) to their exact valid height
/// (`col3` of `ingame_levelmaps.txt`, ZERO magenta padding!), preserves exact 1:1 map aspect ratio,
/// overlays live Fog of War, and draws all 17 authentic `images/map_icons/Icon-battlemap-*.tc` icons!
pub fn draw_big_battle_map(
    world: &BattleWorld,
    cam: &mut BattleCamera,
    pak: &PakArchive,
    db: &GameDatabase,
    assets: &mut RenderAssets,
    allow_click: bool,
) -> bool {
    set_default_camera();
    gl_use_default_material();
    let sw = screen_width();
    let sh = screen_height();
    let lang = db.language;
    draw_rectangle(0.0, 0.0, sw, sh, Color::new(0.02, 0.03, 0.02, 0.82));

    let map_w = (world.level.max_x as f32 - world.level.min_x as f32).max(1.0);
    let map_h = (world.level.max_y as f32 - world.level.min_y as f32).max(1.0);
    let map_aspect = map_w / map_h;

    let box_h = (sh - 76.0).clamp(500.0, 880.0);
    let avail_h = box_h - 102.0;
    let avail_w_max = (sw - 120.0).clamp(480.0, 960.0);
    let (mw, mh) = if avail_h * map_aspect <= avail_w_max - 32.0 {
        (avail_h * map_aspect, avail_h)
    } else {
        let w = avail_w_max - 32.0;
        (w, w / map_aspect)
    };
    let box_w = (mw + 40.0).clamp(520.0, avail_w_max);
    let bx = (sw - box_w) * 0.5;
    let by = (sh - box_h) * 0.5;
    draw_panel(bx, by, box_w, box_h);

    let time_lbl = db
        .level_times
        .get(&world.level.filename.to_ascii_lowercase())
        .map(|s| s.as_str())
        .unwrap_or(&world.level.filename);
    draw_ptg_header(
        pak,
        assets,
        bx + 14.0,
        by + 10.0,
        box_w - 156.0,
        36.0,
        &format!("{} — {}", loc(lang, "map_hdr"), time_lbl),
    );
    let mut close = ptg_soft_key_button(
        pak,
        assets,
        false,
        bx + box_w - 134.0,
        by + 10.0,
        120.0,
        36.0,
        loc(lang, "close_btn"),
        false,
    );

    let mx0 = bx + (box_w - mw) * 0.5;
    let my0 = by + 54.0 + (avail_h - mh) * 0.5;
    draw_rectangle(mx0 - 3.0, my0 - 3.0, mw + 6.0, mh + 6.0, Color::new(0.05, 0.06, 0.05, 1.0));

    // Draw official cropped aerial tactical map (`col3` removes 100% of bottom magenta padding!) + live FoW mask!
    let official_map = db
        .ingame_levelmaps
        .get(&world.level.filename.to_ascii_lowercase())
        .and_then(|(p, ch)| assets.get_ui_hd_cropped(pak, p, *ch));
    if let Some(ref btex) = official_map {
        draw_texture_ex(
            btex,
            mx0,
            my0,
            WHITE,
            DrawTextureParams {
                dest_size: Some(vec2(mw, mh)),
                ..Default::default()
            },
        );
        if let Some(ref ftex) = assets.fow_mask_tex {
            draw_texture_ex(
                ftex,
                mx0,
                my0,
                WHITE,
                DrawTextureParams {
                    dest_size: Some(vec2(mw, mh)),
                    ..Default::default()
                },
            );
        }
    } else if let Some(ref mtex) = assets.minimap_tex {
        draw_texture_ex(
            mtex,
            mx0,
            my0,
            WHITE,
            DrawTextureParams {
                dest_size: Some(vec2(mw, mh)),
                ..Default::default()
            },
        );
    }
    draw_rectangle_lines(mx0, my0, mw, mh, 2.0, COL_BORDER);

    let to_bm = |wx: f32, wy: f32| -> (f32, f32) {
        let nx = ((wx - world.level.min_x as f32) / map_w).clamp(0.0, 1.0);
        let ny = ((wy - world.level.min_y as f32) / map_h).clamp(0.0, 1.0);
        (mx0 + nx * mw, my0 + ny * mh)
    };

    if let Some((x0, y0, x1, y1)) = world.extraction_zone {
        let (ex0, ey0) = to_bm(x0, y0);
        let (ex1, ey1) = to_bm(x1, y1);
        draw_rectangle(ex0, ey0, (ex1 - ex0).max(14.0), (ey1 - ey0).max(14.0), Color::new(0.24, 0.92, 0.42, 0.28));
        draw_rectangle_lines(ex0, ey0, (ex1 - ex0).max(14.0), (ey1 - ey0).max(14.0), 2.2, Color::new(0.32, 0.98, 0.46, 0.95));
    }

    let viewer = world.view_faction();
    for hs in &world.hotspots {
        let (hx, hy) = to_bm(hs.x, hs.y);
        let ic_path = match hs.owner {
            Some(f) if f == viewer => Some("images/map_icons/Icon-battlemap-own-hotspot.tc"),
            Some(_) => Some("images/map_icons/Icon-battlemap-enemy-hotspo.tc"),
            None => None,
        };
        if let Some(p) = ic_path.and_then(|path| assets.get_ui_hd(pak, path)) {
            draw_texture_ex(
                &p,
                hx - 12.0,
                hy - 12.0,
                WHITE,
                DrawTextureParams {
                    dest_size: Some(vec2(24.0, 24.0)),
                    ..Default::default()
                },
            );
        } else {
            draw_rectangle_lines(hx - 7.0, hy - 7.0, 14.0, 14.0, 2.2, COL_GOLD);
        }
    }
    for p in &world.props {
        if (p.is_objective || p.is_protect_objective) && !p.destroyed {
            let (ox, oy) = to_bm(p.x, p.y);
            let col = if p.is_protect_objective { Color::new(0.30, 0.85, 1.0, 1.0) } else { COL_GOLD };
            draw_rectangle(ox - 6.0, oy - 6.0, 12.0, 12.0, col);
            draw_rectangle_lines(ox - 6.0, oy - 6.0, 12.0, 12.0, 1.4, BLACK);
        }
    }
    for (i, u) in world.units.iter().enumerate() {
        if !u.alive || u.mounted_in.is_some() || (u.faction != viewer && !u.spotted) {
            continue;
        }
        let (ux, uy) = to_bm(u.x, u.y);
        let icon_path = if u.is_vehicle {
            let is_gun = u.is_stationary;
            let is_tank = matches!(u.branch.as_str(), "mediumtank" | "heavytank" | "assaulttank");
            if u.passengers.is_empty() {
                if is_gun {
                    "images/map_icons/Icon-battlemap-null-gun.tc"
                } else if is_tank {
                    "images/map_icons/Icon-battlemap-null-tank.tc"
                } else {
                    "images/map_icons/Icon-battlemap-null-truck.tc"
                }
            } else if u.faction != viewer {
                if is_gun {
                    "images/map_icons/Icon-battlemap-enemy-gun.tc"
                } else if is_tank {
                    "images/map_icons/Icon-battlemap-enemy-tank.tc"
                } else {
                    "images/map_icons/Icon-battlemap-enemy-truck.tc"
                }
            } else if u.is_ai_controlled {
                if is_gun {
                    "images/map_icons/Icon-battlemap-allied-gun.tc"
                } else if is_tank {
                    "images/map_icons/Icon-battlemap-allied-tank.tc"
                } else {
                    "images/map_icons/Icon-battlemap-allied-truck.tc"
                }
            } else if is_gun {
                "images/map_icons/Icon-battlemap-own-gun.tc"
            } else if is_tank {
                "images/map_icons/Icon-battlemap-own-tank.tc"
            } else {
                "images/map_icons/Icon-battlemap-own-truck.tc"
            }
        } else if u.faction != viewer {
            "images/map_icons/Icon-battlemap-enemy-soldie.tc"
        } else if u.is_ai_controlled {
            "images/map_icons/Icon-battlemap-allied-soldi.tc"
        } else {
            "images/map_icons/Icon-battlemap-own-soldier.tc"
        };

        if let Some(ic) = assets.get_ui_hd(pak, icon_path) {
            let aspect = (ic.width() / ic.height().max(1.0)).clamp(0.6, 1.8);
            let ih = if u.is_vehicle { 18.0 } else { 13.0 };
            let iw = ih * aspect;
            draw_rectangle(ux - iw * 0.5 - 1.0, uy - ih * 0.5 - 1.0, iw + 2.0, ih + 2.0, Color::new(0.0, 0.0, 0.0, 0.45));
            draw_texture_ex(
                &ic,
                ux - iw * 0.5,
                uy - ih * 0.5,
                WHITE,
                DrawTextureParams {
                    dest_size: Some(vec2(iw, ih)),
                    ..Default::default()
                },
            );
        } else {
            draw_rectangle(ux - 4.0, uy - 4.0, 8.0, 8.0, COL_GOLD);
        }
        if world.selected_unit == Some(i) {
            draw_circle_lines(ux, uy, 11.0, 2.0, WHITE);
        }
    }

    // Current camera viewport box clamped cleanly inside the fitted battle map
    let tl = cam.screen_to_world(0.0, 46.0);
    let br = cam.screen_to_world(sw, sh - 168.0);
    let (vx0, vy0) = to_bm(tl.x, tl.y);
    let (vx1, vy1) = to_bm(br.x, br.y);
    draw_rectangle_lines(vx0, vy0, (vx1 - vx0).max(12.0), (vy1 - vy0).max(10.0), 1.8, WHITE);

    draw_text_fit(
        assets,
        loc(lang, "map_legend"),
        bx + 18.0,
        by + box_h - 16.0,
        box_w - 36.0,
        13,
        10,
        false,
        COL_MUTED,
    );

    if allow_click {
        let (mx, my) = mouse_position();
        if mx >= mx0 && mx <= mx0 + mw && my >= my0 && my <= my0 + mh && is_mouse_button_pressed(MouseButton::Left) {
            let nx = ((mx - mx0) / mw).clamp(0.0, 1.0);
            let ny = ((my - my0) / mh).clamp(0.0, 1.0);
            cam.x = world.level.min_x as f32 + nx * map_w;
            cam.y = world.level.min_y as f32 + ny * map_h;
            cam.clamp_to_bounds(
                world.level.min_x as f32,
                world.level.min_y as f32,
                world.level.max_x as f32,
                world.level.max_y as f32,
            );
            close = true;
        }
    }
    close
}

/// Authentic In-Game Pause Menu (`[ESC]`), preventing accidental mission loss!
pub fn draw_pause_menu(
    pak: &PakArchive,
    db: &GameDatabase,
    assets: &mut RenderAssets,
    muted: bool,
    confirm_quit: &mut bool,
    allow_click: bool,
    is_campaign: bool,
) -> PauseAction {
    set_ui_hover_suppressed(false);
    set_default_camera();
    gl_use_default_material();
    let sw = screen_width();
    let sh = screen_height();
    let lang = db.language;
    draw_rectangle(0.0, 0.0, sw, sh, Color::new(0.02, 0.03, 0.02, 0.76));

    let mw = 480.0;
    let mh = 438.0;
    let mx0 = (sw - mw) * 0.5;
    let my0 = (sh - mh) * 0.5;
    draw_panel(mx0, my0, mw, mh);
    draw_ptg_header(pak, assets, mx0 + 18.0, my0 + 16.0, mw - 36.0, 44.0, loc(lang, "pause_hdr"));
    draw_ptg_divider(pak, assets, mx0 + 22.0, my0 + 68.0, mw - 44.0);

    let bx = mx0 + 30.0;
    let bw = mw - 60.0;
    let bh = 46.0;
    let gap = 10.0;
    let mut y = my0 + 82.0;
    let mut act = PauseAction::None;

    if ptg_menu_button(pak, assets, bx, y, bw, bh, loc(lang, "pause_resume"), true, false, false) {
        *confirm_quit = false;
        act = PauseAction::Resume;
    }
    y += bh + gap;
    if ptg_menu_button(pak, assets, bx, y, bw, bh, loc(lang, "battle_map"), false, false, false) {
        *confirm_quit = false;
        act = PauseAction::OpenBigMap;
    }
    y += bh + gap;
    if ptg_menu_button(pak, assets, bx, y, bw, bh, loc(lang, "help_btn"), false, false, false) {
        *confirm_quit = false;
        act = PauseAction::OpenHelp;
    }
    y += bh + gap;
    if ptg_menu_button(
        pak,
        assets,
        bx,
        y,
        bw,
        bh,
        &format!("FILTER [F2]: {}", assets.filter_mode.label()),
        false,
        false,
        false,
    ) {
        *confirm_quit = false;
        act = PauseAction::ToggleFilter;
    }
    y += bh + gap;
    if ptg_menu_button(
        pak,
        assets,
        bx,
        y,
        bw,
        bh,
        if muted { "AUDIO [F3]: MUTED" } else { "AUDIO [F3]: SFX & VOICES ON" },
        false,
        false,
        false,
    ) {
        *confirm_quit = false;
        act = PauseAction::ToggleMute;
    }
    y += bh + gap + 6.0;
    let quit_lbl = if *confirm_quit {
        // In the campaign, aborting counts as a lost mission (casualties so far are permanent).
        if is_campaign {
            loc(lang, "pause_confirm_campaign")
        } else {
            loc(lang, "pause_confirm")
        }
    } else {
        loc(lang, "pause_quit")
    };
    if ptg_menu_button(pak, assets, bx, y, bw, bh, quit_lbl, *confirm_quit, true, false)
        && allow_click {
            if *confirm_quit {
                *confirm_quit = false;
                act = PauseAction::QuitToHq;
            } else {
                *confirm_quit = true;
            }
        }
    if allow_click { act } else { PauseAction::None }
}

/// Official Help & Controls Overlay using `images/help/gameoverlay-help.tc` + official translated `id_0180`!
pub fn draw_help_overlay(
    pak: &PakArchive,
    db: &GameDatabase,
    assets: &mut RenderAssets,
) -> bool {
    set_ui_hover_suppressed(false);
    set_default_camera();
    gl_use_default_material();
    let sw = screen_width();
    let sh = screen_height();
    let lang = db.language;
    draw_rectangle(0.0, 0.0, sw, sh, Color::new(0.02, 0.03, 0.02, 0.84));

    let mw = (sw - 120.0).clamp(640.0, 960.0);
    let mh = (sh - 100.0).clamp(460.0, 660.0);
    let mx0 = (sw - mw) * 0.5;
    let my0 = (sh - mh) * 0.5;
    draw_panel(mx0, my0, mw, mh);
    draw_ptg_header(pak, assets, mx0 + 18.0, my0 + 14.0, mw - 170.0, 44.0, loc(lang, "help_btn"));
    let close = ptg_soft_key_button(
        pak,
        assets,
        false,
        mx0 + mw - 144.0,
        my0 + 14.0,
        126.0,
        44.0,
        loc(lang, "close_btn"),
        false,
    );
    draw_ptg_divider(pak, assets, mx0 + 20.0, my0 + 66.0, mw - 40.0);

    // Left: Official N-Gage Tactical HUD diagram (`images/help/gameoverlay-help.tc`) + official `id_0180` text!
    let col_w = (mw - 60.0) * 0.48;
    let lx = mx0 + 22.0;
    let rx = lx + col_w + 18.0;
    let cy = my0 + 78.0;

    if let Some(htex) = assets.get_ui_hd(pak, "images/help/gameoverlay-help.tc") {
        let iw = col_w.min(400.0);
        let ih = iw * (htex.height() / htex.width().max(1.0));
        let ih = ih.min(220.0);
        draw_texture_ex(
            &htex,
            lx + (col_w - iw) * 0.5,
            cy,
            WHITE,
            DrawTextureParams {
                dest_size: Some(vec2(iw, ih)),
                ..Default::default()
            },
        );
        let legend = db.tr("id_0180");
        draw_wrapped_text_clipped(assets, legend, lx, cy + ih + 12.0, col_w, mh - ih - 110.0, 14, 0, COL_TEXT);
    }

    // Right: Crisp PC Tactical Controls reference (dynamic vertical pitch so all 12 rows fit at 1200x675 & 600p!)
    let controls = [
        ("WASD / Arrows / Middle-Drag", "Pan battlefield camera"),
        ("Mouse Wheel", "Zoom camera (or adjust Aim AP when locked)"),
        ("Left-Click Ground", "Move selected soldier / vehicle"),
        ("Left-Click Enemy (1st)", "Lock Target (opens Up/Down AP arrows)"),
        ("Up / Down / Wheel / Enter", "Adjust Aim AP for higher % & Fire"),
        ("Right-Click", "Cancel Lock / Return to Move / Quick Move"),
        ("TAB / 1..5", "Next Soldier / Select Weapon Slot 1..5"),
        ("Z / X / C  (or 8 / 0)", "Stand / Crouch / Prone stance"),
        ("F (or 6)  |  L (or 9)", "Manual Fire Mode  |  Set Overwatch Direction"),
        ("R  |  E", "Reload Magazine (3 AP)  |  Mount / Exit Vehicle"),
        ("B  |  Space  |  Enter", "Full Battle Map  |  Center Unit  |  End Turn"),
        ("F2  |  F3  |  F11  |  ESC", "4x HD Filter  |  Mute Audio  |  Fullscreen  |  Pause"),
    ];
    let row_step = ((mh - 104.0) / controls.len() as f32).clamp(28.0, 42.0);
    let desc_off = (row_step * 0.44).clamp(13.0, 18.0);
    let mut ty = cy + 14.0;
    for (k, desc) in controls {
        draw_text_fit(assets, k, rx, ty, col_w, 14, 10, true, COL_GOLD);
        draw_text_fit(assets, desc, rx + 8.0, ty + desc_off, col_w - 8.0, 13, 9, false, COL_TEXT);
        ty += row_step;
    }
    close
}

/// Official Pathway to Glory 2P Hotseat turn-handoff privacy screen using `images/menu/bg-nextturn.tc`.
/// Hides the battlefield & Fog of War between turns until the incoming commander confirms!
pub fn draw_hotseat_handoff_screen(
    pak: &PakArchive,
    db: &GameDatabase,
    assets: &mut RenderAssets,
    next_faction: Faction,
    turn_number: u32,
) -> bool {
    set_default_camera();
    gl_use_default_material();
    let sw = screen_width();
    let sh = screen_height();
    clear_background(Color::new(0.05, 0.05, 0.04, 1.0));

    // Aspect-preserving cover-crop of `bg-nextturn.tc` (176x208) so widescreen displays NEVER stretch it >2x!
    if let Some(bg) = assets.get_ui_hd(pak, "images/menu/bg-nextturn.tc") {
        let tw = bg.width().max(1.0);
        let th = bg.height().max(1.0);
        let scale = (sw / tw).max(sh / th);
        let dw = tw * scale;
        let dh = th * scale;
        draw_texture_ex(
            &bg,
            (sw - dw) * 0.5,
            (sh - dh) * 0.5,
            Color::new(0.92, 0.89, 0.82, 1.0),
            DrawTextureParams {
                dest_size: Some(vec2(dw, dh)),
                ..Default::default()
            },
        );
    }
    draw_rectangle(0.0, 0.0, sw, sh, Color::new(0.04, 0.04, 0.03, 0.52));

    let bw = 540.0;
    let bh = 310.0;
    let bx = (sw - bw) * 0.5;
    let by = (sh - bh) * 0.5;
    draw_ptg_stone_plate(
        pak,
        assets,
        bx,
        by,
        bw,
        bh,
        "images/menu/ingame/Game-overlay.tc",
        Color::new(0.70, 0.68, 0.60, 1.0),
    );
    draw_ptg_recessed_well(bx + 14.0, by + 14.0, bw - 28.0, bh - 28.0, Color::new(0.11, 0.11, 0.09, 0.90));

    let lang = db.language;
    let fac_loc = if next_faction == Faction::Allies {
        loc(lang, "allies_word")
    } else {
        loc(lang, "axis_word")
    };
    let hdr = format!("{} — {} {}", fac_loc, loc(lang, "turn_word"), turn_number);
    draw_ptg_header(pak, assets, bx + 26.0, by + 26.0, bw - 52.0, 46.0, &hdr);

    let flag_tc = if next_faction == Faction::Allies {
        "images/flags/Flag-us.tc"
    } else {
        "images/flags/Flag-ger.tc"
    };
    if let Some(ftex) = assets.get_ui_hd(pak, flag_tc) {
        let fw = 68.0;
        let fh = fw * (ftex.height() / ftex.width().max(1.0));
        draw_texture_ex(
            &ftex,
            bx + (bw - fw) * 0.5,
            by + 92.0,
            WHITE,
            DrawTextureParams {
                dest_size: Some(vec2(fw, fh.min(54.0))),
                ..Default::default()
            },
        );
    }

    let prompt = format!("{} — {}", loc(lang, "pass_controls"), fac_loc);
    draw_text_centered_fit(assets, &prompt, bx + 28.0, by + 156.0, bw - 56.0, 30.0, 20, 14, true, COL_GOLD);
    let sub = loc(lang, "hotseat_sub");
    draw_text_centered_fit(assets, sub, bx + 28.0, by + 188.0, bw - 56.0, 24.0, 14, 11, false, COL_MUTED);

    let clicked = ptg_soft_key_button(
        pak,
        assets,
        true,
        bx + (bw - 240.0) * 0.5,
        by + bh - 76.0,
        240.0,
        46.0,
        loc(db.language, "resume_btn"),
        true,
    );
    clicked || is_key_pressed(KeyCode::Enter) || is_key_pressed(KeyCode::Space)
}
