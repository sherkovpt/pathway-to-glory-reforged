pub mod battle_renderer;
pub mod slideshow;

use crate::assets::eob::EobObject;
use crate::assets::pak::PakArchive;
use crate::assets::tc::TcImage;
use crate::assets::upscale::{upscale_4x_hd, XBR_HD_FRAGMENT_SHADER, XBR_HD_VERTEX_SHADER};
use crate::game::unit::Faction;
use macroquad::prelude::*;
use std::collections::HashMap;
use std::path::PathBuf;

/// Fixed pre-baked font pixel sizes so macroquad's GPU font atlas NEVER grows or calls
/// `delete_texture()` mid-frame (which causes severe UI flickering on Windows OpenGL/WGL).
pub const FONT_BOLD_SIZES: [u16; 3] = [16, 24, 36];
pub const FONT_REG_SIZES: [u16; 2] = [16, 22];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum VisualFilterMode {
    Hd4xXbr,
    CrispPixel4x,
}

impl VisualFilterMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Hd4xXbr => "2.5D HD Remaster",
            Self::CrispPixel4x => "Classic Pixel",
        }
    }
    pub fn toggle(self) -> Self {
        match self {
            Self::Hd4xXbr => Self::CrispPixel4x,
            Self::CrispPixel4x => Self::Hd4xXbr,
        }
    }
}

pub struct CachedSprite {
    pub frames: Vec<Texture2D>,
    pub opaque_max_y: Vec<f32>, // Bottom-most opaque pixel row (+1) per frame for exact trench foot-clipping!
    pub has_alpha_edge_v: bool, // True for alpha-feathered road/shore/grass edges -> clamp V instead of fract()!
    pub orig_w: f32,
    pub orig_h: f32,
}

pub struct RenderAssets {
    pub raw_sprites: HashMap<String, Option<CachedSprite>>,
    pub ui_hd_textures: HashMap<String, Option<Texture2D>>,
    pub external_pngs: HashMap<String, Option<Texture2D>>,
    pub eob_cache: HashMap<String, Option<EobObject>>,
    pub eob_id_map: HashMap<u32, String>,
    pub hd_material: Option<Material>,
    pub filter_mode: VisualFilterMode,
    pub font_bold: Option<Font>,
    pub font_regular: Option<Font>,
    pub minimap_tex: Option<Texture2D>,
    pub fow_mask_tex: Option<Texture2D>,
    pub world_fow_tex: Option<Texture2D>,
    pub world_fow_version: u64,
    pub minimap_version: u64,
    /// Cached hover A* preview keyed by `(unit_idx, su_gx, su_gy, gx, gy, unit_ap, stance_u8, nav_version)` -> avoids 60Hz A* lag with zero stale paths!
    pub hover_path_cache: Option<((usize, i32, i32, i32, i32, i32, u8, u64), Option<(Vec<(f32, f32)>, i32)>)>,
    /// Cached authentic WWII photographic soldier portraits restored from `images/menu/soldier_faces/big/*.tc`.
    restored_portraits: HashMap<String, Option<Texture2D>>,
    /// Cached authentic WWII studio weapon photographs restored from `images/gear_pics/b_guns/*.tc`.
    restored_weapons: HashMap<String, Option<Texture2D>>,
    assets_hd_root: Option<PathBuf>,
}

fn locate_assets_hd_root() -> Option<PathBuf> {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            for rel in ["assets_hd", "../assets_hd", "../../assets_hd"] {
                let p = dir.join(rel);
                if p.is_dir() {
                    return Some(p);
                }
            }
        }
    }
    for rel in ["assets_hd", "../assets_hd"] {
        let p = PathBuf::from(rel);
        if p.is_dir() {
            return Some(p);
        }
    }
    None
}

fn ui_preload_chars() -> Vec<char> {
    let mut chars: Vec<char> = (32u32..=126u32).filter_map(char::from_u32).collect();
    chars.extend((160u32..=255u32).filter_map(char::from_u32));
    chars.extend(['—', '–', '•', '…', '«', '»', '“', '”', '‘', '’', '™', '€', 'Œ', 'œ', 'Š', 'š', 'Ž', 'ž', 'Ÿ']);
    chars
}

fn try_load_system_font(candidates: &[&str], base_sizes: &[u16]) -> Option<Font> {
    let dpi = miniquad::window::dpi_scale().max(1.0);
    let chars = ui_preload_chars();
    for &path in candidates {
        if let Ok(bytes) = std::fs::read(path) {
            if let Ok(mut font) = load_ttf_font_from_bytes(&bytes) {
                font.set_filter(FilterMode::Linear);
                for &sz in base_sizes {
                    let eff = (sz as f32 * dpi).ceil() as u16;
                    font.populate_font_cache(&chars, eff);
                }
                return Some(font);
            }
        }
    }
    None
}

impl RenderAssets {
    pub fn new() -> Self {
        let hd_material = load_material(
            ShaderSource::Glsl {
                vertex: XBR_HD_VERTEX_SHADER,
                fragment: XBR_HD_FRAGMENT_SHADER,
            },
            MaterialParams {
                uniforms: vec![
                    UniformDesc::new("TexSize", UniformType::Float2),
                    UniformDesc::new("Mode", UniformType::Float1),
                    UniformDesc::new("TileRepeat", UniformType::Float2),
                    UniformDesc::new("UvMaxY", UniformType::Float1),
                    UniformDesc::new("IsWater", UniformType::Float1),
                    UniformDesc::new("BumpStrength", UniformType::Float1),
                    UniformDesc::new("Time", UniformType::Float1),
                    UniformDesc::new("SunTint", UniformType::Float3),
                    UniformDesc::new("Light0", UniformType::Float4),
                    UniformDesc::new("LightCol0", UniformType::Float3),
                    UniformDesc::new("Light1", UniformType::Float4),
                    UniformDesc::new("LightCol1", UniformType::Float3),
                    UniformDesc::new("Light2", UniformType::Float4),
                    UniformDesc::new("LightCol2", UniformType::Float3),
                    UniformDesc::new("Light3", UniformType::Float4),
                    UniformDesc::new("LightCol3", UniformType::Float3),
                ],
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
        .expect("Failed to compile 4x HD xBR shader");

        let font_bold = try_load_system_font(
            &[
                "C:\\Windows\\Fonts\\segoeuib.ttf",
                "C:\\Windows\\Fonts\\arialbd.ttf",
                "C:\\Windows\\Fonts\\tahomabd.ttf",
            ],
            &FONT_BOLD_SIZES,
        );
        let font_regular = try_load_system_font(
            &[
                "C:\\Windows\\Fonts\\segoeui.ttf",
                "C:\\Windows\\Fonts\\arial.ttf",
                "C:\\Windows\\Fonts\\tahoma.ttf",
            ],
            &FONT_REG_SIZES,
        );

        Self {
            raw_sprites: HashMap::new(),
            ui_hd_textures: HashMap::new(),
            external_pngs: HashMap::new(),
            eob_cache: HashMap::new(),
            eob_id_map: HashMap::new(),
            hd_material: Some(hd_material),
            filter_mode: VisualFilterMode::Hd4xXbr,
            font_bold,
            font_regular,
            minimap_tex: None,
            fow_mask_tex: None,
            world_fow_tex: None,
            world_fow_version: 0,
            minimap_version: 0,
            hover_path_cache: None,
            restored_portraits: HashMap::new(),
            restored_weapons: HashMap::new(),
            assets_hd_root: locate_assets_hd_root(),
        }
    }

    #[cfg(test)]
    pub fn new_headless() -> Self {
        Self {
            raw_sprites: HashMap::new(),
            ui_hd_textures: HashMap::new(),
            external_pngs: HashMap::new(),
            eob_cache: HashMap::new(),
            eob_id_map: HashMap::new(),
            hd_material: None,
            filter_mode: VisualFilterMode::Hd4xXbr,
            font_bold: None,
            font_regular: None,
            minimap_tex: None,
            fow_mask_tex: None,
            world_fow_tex: None,
            world_fow_version: 0,
            minimap_version: 0,
            hover_path_cache: None,
            restored_portraits: HashMap::new(),
            restored_weapons: HashMap::new(),
            assets_hd_root: locate_assets_hd_root(),
        }
    }

    /// Sets per-frame global theater lighting & up to 4 live combat dynamic lights on the Remaster HD shader.
    pub fn set_frame_lighting(
        &self,
        time: f32,
        sun_tint: Vec3,
        lights: &[([f32; 4], [f32; 3]); 4],
    ) {
        if let Some(ref mat) = self.hd_material {
            mat.set_uniform("Time", time);
            mat.set_uniform("SunTint", sun_tint);
            let names = [
                ("Light0", "LightCol0"),
                ("Light1", "LightCol1"),
                ("Light2", "LightCol2"),
                ("Light3", "LightCol3"),
            ];
            for (i, (pn, cn)) in names.iter().enumerate() {
                let (p, c) = lights[i];
                mat.set_uniform(pn, vec4(p[0], p[1], p[2], p[3]));
                mat.set_uniform(cn, vec3(c[0], c[1], c[2]));
            }
        }
    }

    pub fn bind_hd_shader_full(
        &self,
        tex: &Texture2D,
        repeat_u: bool,
        repeat_v: bool,
        is_water: bool,
        bump_strength: f32,
        uv_max_y: f32,
    ) {
        if let Some(ref mat) = self.hd_material {
            mat.set_uniform("TexSize", vec2(tex.width(), tex.height()));
            mat.set_uniform(
                "Mode",
                match self.filter_mode {
                    VisualFilterMode::Hd4xXbr => 0.0f32,
                    VisualFilterMode::CrispPixel4x => 1.0f32,
                },
            );
            mat.set_uniform(
                "TileRepeat",
                vec2(
                    if repeat_u { 1.0f32 } else { 0.0f32 },
                    if repeat_v { 1.0f32 } else { 0.0f32 },
                ),
            );
            mat.set_uniform("UvMaxY", uv_max_y.clamp(0.01, 1.0));
            mat.set_uniform("IsWater", if is_water { 1.0f32 } else { 0.0f32 });
            mat.set_uniform("BumpStrength", bump_strength);
            gl_use_material(mat);
        }
    }

    pub fn bind_hd_shader_ex(
        &self,
        tex: &Texture2D,
        tile_repeat: bool,
        is_water: bool,
        bump_strength: f32,
    ) {
        self.bind_hd_shader_full(tex, tile_repeat, tile_repeat, is_water, bump_strength, 1.0);
    }

    pub fn bind_hd_shader(&self, tex: &Texture2D, tile_repeat: bool) {
        self.bind_hd_shader_ex(tex, tile_repeat, false, if tile_repeat { 0.28 } else { 0.20 });
    }

    pub fn unbind_shader(&self) {
        gl_use_default_material();
    }

    /// Frees GPU VRAM held by temporary slideshow frames (Macroquad 0.4 Texture2D auto-deletes on Drop!).
    pub fn clear_slideshow_cache(&mut self) {
        self.ui_hd_textures.retain(|k, _| {
            let l = k.to_ascii_lowercase();
            !l.contains("slideshow") && !l.starts_with("slide:")
        });
    }

    /// Frees level-specific map sprites & textures when switching maps (prevents unbounded VRAM/RAM growth!).
    pub fn clear_level_caches(&mut self) {
        self.raw_sprites.clear();
        self.eob_cache.clear();
        self.minimap_tex = None;
        self.fow_mask_tex = None;
        self.world_fow_tex = None;
        self.world_fow_version = 0;
        self.minimap_version = 0;
        self.hover_path_cache = None;
    }

    /// Loads a slideshow `.tc` frame without CPU 4x EPX stalls (stores original dimensions for overscan framing)
    /// and tags it under `"slide:<path>"` so `clear_slideshow_cache()` releases 100% of its VRAM on exit!
    pub fn get_slideshow_frame(&mut self, pak: &PakArchive, path: &str) -> Option<(Texture2D, f32, f32)> {
        let key = format!("slide:{}", path);
        if !self.ui_hd_textures.contains_key(&key) {
            let loaded = pak
                .read_path(path)
                .and_then(|raw| TcImage::decode(&raw))
                .and_then(|tc| {
                    let frame0 = tc.frames.first()?;
                    let img = Image {
                        bytes: frame0.clone(),
                        width: tc.width,
                        height: tc.height,
                    };
                    let tex = Texture2D::from_image(&img);
                    tex.set_filter(FilterMode::Linear);
                    Some(tex)
                });
            self.ui_hd_textures.insert(key.clone(), loaded);
        }
        self.ui_hd_textures
            .get(&key)
            .and_then(|o| o.clone())
            .map(|t| {
                let (w, h) = (t.width(), t.height());
                (t, w, h)
            })
    }

    pub fn reset_minimap(&mut self) {
        self.minimap_tex = None;
        self.fow_mask_tex = None;
        self.world_fow_tex = None;
        self.world_fow_version = 0;
        self.minimap_version = 0;
        self.hover_path_cache = None;
    }

    /// Loads an external crisp high-resolution PNG from `assets_hd/<rel_path>` (synchronously from disk, cached once).
    pub fn get_hd_png(&mut self, rel_path: &str) -> Option<Texture2D> {
        if !self.external_pngs.contains_key(rel_path) {
            let loaded = self.assets_hd_root.as_ref().and_then(|root| {
                let full = root.join(rel_path);
                let bytes = std::fs::read(&full).ok()?;
                let tex = Texture2D::from_file_with_format(&bytes, Some(ImageFormat::Png));
                tex.set_filter(FilterMode::Linear);
                Some(tex)
            });
            self.external_pngs.insert(rel_path.to_string(), loaded);
        }
        self.external_pngs.get(rel_path).and_then(|o| o.clone())
    }

    /// Resolves a soldier/vehicle portrait:
    /// - For ALL soldiers (151 original live-action actors in `data.pak`), loads the high-resolution
    ///   `176x208` studio photograph from `images/menu/soldier_faces/big/<Name>.tc` and applies
    ///   authentic photographic restoration (ARGB4444 de-banding, bust auto-framing, Catmull-Rom
    ///   bicubic, subtle archival WWII film grading & organic darkroom studio backdrop — zero AI look!).
    /// - For armored vehicles, loads the vehicle card from `assets_hd/portraits/veh_*.png`.
    pub fn get_portrait(&mut self, pak: &PakArchive, key: &str) -> Option<Texture2D> {
        // Vehicle portraits remain on dedicated tank artwork
        match key {
            "hd:veh_us" | "images/gear_pics/icon_sol_us_bazooka.tc" => {
                if let Some(tex) = self.get_hd_png("portraits/veh_us.png") {
                    return Some(tex);
                }
            }
            "hd:veh_ger" | "images/gear_pics/icon_sol_ger_bazooka.tc" => {
                if let Some(tex) = self.get_hd_png("portraits/veh_ger.png") {
                    return Some(tex);
                }
            }
            _ => {}
        }

        // Map legacy `hd:*` saved keys or missing Italian alias to authentic `.tc` soldier_faces filenames
        let canonical_tc: String = match key {
            "hd:allied_0" => "images/menu/soldier_faces/Us-eng-23-026-006.tc".into(),
            "hd:allied_1" => "images/menu/soldier_faces/Us-can-23-004-003.tc".into(),
            "hd:allied_2" => "images/menu/soldier_faces/Us-eng-18-062-002.tc".into(),
            "hd:allied_3" => "images/menu/soldier_faces/Us-aust-23-114-002.tc".into(),
            "hd:allied_4" => "images/menu/soldier_faces/Us-fra-23-rl006-05.tc".into(),
            "hd:allied_5" => "images/menu/soldier_faces/Us-eng-28-071-007.tc".into(),
            "hd:allied_6" => "images/menu/soldier_faces/Us-can-18-014-001.tc".into(),
            "hd:allied_7" => "images/menu/soldier_faces/Us-Can-28-rl029-01.tc".into(),
            "hd:axis_ger" => "images/menu/soldier_faces/Ger-ger-18-002-002.tc".into(),
            "hd:axis_ita" | "images/menu/soldier_faces/Ger-ita-23-001-001.tc" => {
                "images/menu/soldier_faces/Ger-ger-23-024-017.tc".into()
            }
            other => other.to_string(),
        };

        // Resolve `images/menu/soldier_faces/<File>.tc` -> `images/menu/soldier_faces/big/<File>.tc`
        if let Some(fname) = canonical_tc
            .strip_prefix("images/menu/soldier_faces/big/")
            .or_else(|| canonical_tc.strip_prefix("images/menu/soldier_faces/"))
        {
            let big_path = format!("images/menu/soldier_faces/big/{}", fname);
            if !self.restored_portraits.contains_key(&big_path) {
                let is_axis = fname.to_ascii_lowercase().starts_with("ger-");
                let loaded = pak
                    .read_path(&big_path)
                    .and_then(|raw| TcImage::decode(&raw))
                    .map(|tc| {
                        let img = restore_authentic_soldier_portrait(&tc, is_axis);
                        let tex = Texture2D::from_image(&img);
                        tex.set_filter(FilterMode::Linear);
                        tex
                    });
                self.restored_portraits.insert(big_path.clone(), loaded);
            }
            if let Some(tex) = self.restored_portraits.get(&big_path).and_then(|o| o.clone()) {
                return Some(tex);
            }
        }

        self.get_ui_hd(pak, &canonical_tc)
    }

    /// Resolves an authentic restored WWII weapon/gear photograph from `images/gear_pics/b_guns/*.tc`
    /// (all 23 original RedLynx 176px studio weapon photos, de-banded + Catmull-Rom upscaled with natural shadow),
    /// with seamless fallback to `fallback_tc` through the same restoration pipeline.
    pub fn get_weapon_icon(
        &mut self,
        pak: &PakArchive,
        category: &str,
        faction: Faction,
        fallback_tc: &str,
    ) -> Option<Texture2D> {
        let is_axis = faction == Faction::Axis;
        if matches!(
            category,
            "mediumtank" | "heavytank" | "assaulttank" | "lighttank" | "armoredcar" | "armouredcar" | "88mmgun"
        ) {
            let veh_rel = if is_axis {
                "portraits/veh_ger.png"
            } else {
                "portraits/veh_us.png"
            };
            if let Some(tex) = self.get_hd_png(veh_rel) {
                return Some(tex);
            }
        }

        let tc_path: &str = match category {
            "rifle" => {
                if is_axis {
                    "images/gear_pics/b_guns/ger_rifle.tc"
                } else {
                    "images/gear_pics/b_guns/us_rifle.tc"
                }
            }
            "submachinegun" => {
                if is_axis {
                    "images/gear_pics/b_guns/ger_smg.tc"
                } else {
                    "images/gear_pics/b_guns/us_smg.tc"
                }
            }
            "sniperrifle" => {
                if is_axis {
                    "images/gear_pics/b_guns/ger_sniper.tc"
                } else {
                    "images/gear_pics/b_guns/us_sniper.tc"
                }
            }
            "assaultrifle" => {
                if is_axis {
                    "images/gear_pics/b_guns/ger_heavyrifle.tc"
                } else {
                    "images/gear_pics/b_guns/us_heavyrifle.tc"
                }
            }
            "lightmachinegun" | "heavymachinegun" => {
                if is_axis {
                    "images/gear_pics/b_guns/ger_lmg.tc"
                } else {
                    "images/gear_pics/b_guns/us_lmg.tc"
                }
            }
            "pistol" => {
                if is_axis {
                    "images/gear_pics/b_guns/ger_pistol.tc"
                } else {
                    "images/gear_pics/b_guns/us_pistol.tc"
                }
            }
            "rocketlauncherheavy" | "rocketlauncher" => {
                if is_axis {
                    "images/gear_pics/b_guns/ger_bazooka.tc"
                } else {
                    "images/gear_pics/b_guns/us_bazooka.tc"
                }
            }
            "grenade" => {
                if is_axis {
                    "images/gear_pics/b_guns/ger_grenade.tc"
                } else {
                    "images/gear_pics/b_guns/us_grenade.tc"
                }
            }
            "heavygrenade" => {
                if is_axis {
                    "images/gear_pics/b_guns/ger_mine.tc"
                } else {
                    "images/gear_pics/b_guns/us_mine.tc"
                }
            }
            "flamethrower" => {
                if is_axis {
                    "images/gear_pics/b_guns/ger_flamethrower.tc"
                } else {
                    "images/gear_pics/b_guns/us_flamethrower.tc"
                }
            }
            "medikit" => "images/gear_pics/b_guns/medkit.tc",
            "radio" => {
                if is_axis {
                    "images/gear_pics/b_guns/ger_radio.tc"
                } else {
                    "images/gear_pics/b_guns/us_radio.tc"
                }
            }
            "portablemortar" | "mortar" => "images/gear_pics/icon_sol_portablegrenadel.tc",
            _ => fallback_tc,
        };

        if !self.restored_weapons.contains_key(tc_path) {
            let loaded = pak
                .read_path(tc_path)
                .or_else(|| pak.read_path(fallback_tc))
                .and_then(|raw| TcImage::decode(&raw))
                .map(|tc| {
                    let img = restore_authentic_weapon_card(&tc);
                    let tex = Texture2D::from_image(&img);
                    tex.set_filter(FilterMode::Linear);
                    tex
                });
            self.restored_weapons.insert(tc_path.to_string(), loaded);
        }
        if let Some(tex) = self.restored_weapons.get(tc_path).and_then(|o| o.clone()) {
            return Some(tex);
        }
        self.get_ui_hd(pak, fallback_tc)
    }

    pub fn get_sprite(&mut self, pak: &PakArchive, path: &str) -> Option<&CachedSprite> {
        if !self.raw_sprites.contains_key(path) {
            let hd_override = self.assets_hd_root.as_ref().and_then(|root| {
                // Drop-in 4x/8x HD PNG override (`assets_hd/overrides/<path_without_.tc>.png`),
                // automatically preserving exact original `.tc` world scale (`orig_w`, `orig_h`)!
                // Animated `.tc` files need one PNG per frame: `<stem>.png` (frame 0), `<stem>_f1.png`,
                // `<stem>_f2.png`, ... If any frame is missing, the original animated sprite is used instead
                // of freezing the animation on a single HD frame.
                let stem = path.strip_suffix(".tc").unwrap_or(path);
                let dir = root.join("overrides");
                let first = dir.join(format!("{}.png", stem));
                if !first.is_file() {
                    return None;
                }
                let tc = pak.read_path(path).and_then(|raw| TcImage::decode(&raw));
                let n_frames = tc.as_ref().map(|t| t.frames.len()).unwrap_or(1).max(1);
                let mut frame_paths = vec![first];
                for fi in 1..n_frames {
                    frame_paths.push(dir.join(format!("{}_f{}.png", stem, fi)));
                }
                if !frame_paths.iter().all(|p| p.is_file()) {
                    return None;
                }
                let mut frames = Vec::with_capacity(n_frames);
                let mut opaque_max_y = Vec::with_capacity(n_frames);
                let mut has_alpha_edge_v = false;
                let mut orig = tc.as_ref().map(|t| (t.width as f32, t.height as f32));
                for (fi, fp) in frame_paths.iter().enumerate() {
                    let bytes = std::fs::read(fp).ok()?;
                    let img = Image::from_file_with_format(&bytes, Some(ImageFormat::Png)).ok()?;
                    let (iw, ih) = (img.width as usize, img.height as usize);
                    if iw == 0 || ih == 0 {
                        return None;
                    }
                    let (_, oh) = *orig.get_or_insert((iw as f32 * 0.25, ih as f32 * 0.25));
                    if fi == 0 && ih >= 2 {
                        let bot_row = (ih - 1) * iw * 4;
                        has_alpha_edge_v = (0..iw)
                            .any(|x| img.bytes[x * 4 + 3] < 240 || img.bytes[bot_row + x * 4 + 3] < 240);
                    }
                    // Lowest opaque row, converted back to ORIGINAL sprite pixels (used for trench foot-clipping).
                    let max_row = (0..ih)
                        .rev()
                        .find(|&y| (0..iw).any(|x| img.bytes[(y * iw + x) * 4 + 3] > 24))
                        .map(|y| y + 1)
                        .unwrap_or(ih);
                    opaque_max_y.push(max_row as f32 * oh / ih as f32);
                    let tex = Texture2D::from_image(&img);
                    tex.set_filter(FilterMode::Linear);
                    frames.push(tex);
                }
                let (ow, oh) = orig?;
                Some(CachedSprite {
                    frames,
                    opaque_max_y,
                    has_alpha_edge_v,
                    orig_w: ow,
                    orig_h: oh,
                })
            });
            let loaded = hd_override.or_else(|| {
                pak.read_path(path)
                    .and_then(|raw| TcImage::decode(&raw))
                    .map(|tc| {
                        let w = tc.width as usize;
                        let h = tc.height as usize;
                        let mut frames = Vec::with_capacity(tc.frames.len());
                        let mut opaque_max_y = Vec::with_capacity(tc.frames.len());
                        let mut has_alpha_edge_v = false;
                        for (fi, rgba) in tc.frames.into_iter().enumerate() {
                            if fi == 0 && h >= 2 {
                                let top_row = 0;
                                let bot_row = (h - 1) * w * 4;
                                for x in 0..w {
                                    if rgba[top_row + x * 4 + 3] < 240 || rgba[bot_row + x * 4 + 3] < 240 {
                                        has_alpha_edge_v = true;
                                        break;
                                    }
                                }
                            }
                            let mut max_y = 0usize;
                            for y in (0..h).rev() {
                                let row_off = y * w * 4;
                                let mut row_has_opaque = false;
                                for x in 0..w {
                                    if rgba[row_off + x * 4 + 3] > 24 {
                                        row_has_opaque = true;
                                        break;
                                    }
                                }
                                if row_has_opaque {
                                    max_y = y + 1;
                                    break;
                                }
                            }
                            opaque_max_y.push(if max_y > 0 { max_y as f32 } else { h as f32 });
                            let img = Image {
                                bytes: rgba,
                                width: tc.width,
                                height: tc.height,
                            };
                            let tex = Texture2D::from_image(&img);
                            // Linear: the HD shader always samples exact texel centres, so this only
                            // smooths plain-material draws of sprites (cast shadows, outlines, rings).
                            tex.set_filter(FilterMode::Linear);
                            frames.push(tex);
                        }
                        CachedSprite {
                            frames,
                            opaque_max_y,
                            has_alpha_edge_v,
                            orig_w: tc.width as f32,
                            orig_h: tc.height as f32,
                        }
                    })
            });
            self.raw_sprites.insert(path.to_string(), loaded);
        }
        self.raw_sprites.get(path).and_then(|o| o.as_ref())
    }

    pub fn get_ui_hd(&mut self, pak: &PakArchive, path: &str) -> Option<Texture2D> {
        if !self.ui_hd_textures.contains_key(path) {
            let loaded = pak
                .read_path(path)
                .and_then(|raw| TcImage::decode(&raw))
                .and_then(|tc| {
                    let frame0 = tc.frames.first()?;
                    let (w, h, bytes) = if (tc.width as usize) * (tc.height as usize) <= 256 * 256 {
                        upscale_4x_hd(frame0, tc.width as usize, tc.height as usize)
                    } else {
                        (tc.width as usize, tc.height as usize, frame0.clone())
                    };
                    let img = Image {
                        bytes,
                        width: w as u16,
                        height: h as u16,
                    };
                    let tex = Texture2D::from_image(&img);
                    tex.set_filter(FilterMode::Linear);
                    Some(tex)
                });
            self.ui_hd_textures.insert(path.to_string(), loaded);
        }
        self.ui_hd_textures.get(path).and_then(|o| o.clone())
    }

    /// Loads an official `images/level_maps/ingame/*.tc` aerial tactical map cropped to its exact valid
    /// pixel height `crop_h` (3rd column of `data/level/ingame_levelmaps.txt`), stripping 100% of the
    /// bottom `#DD33DD` power-of-two magenta padding and cleaning any 4x4-block magenta fringe at the seam!
    pub fn get_ui_hd_cropped(
        &mut self,
        pak: &PakArchive,
        path: &str,
        crop_h: u16,
    ) -> Option<Texture2D> {
        let key = format!("{}#h{}", path, crop_h);
        if !self.ui_hd_textures.contains_key(&key) {
            let loaded = pak
                .read_path(path)
                .and_then(|raw| TcImage::decode(&raw))
                .and_then(|tc| {
                    let frame0 = tc.frames.first()?;
                    let w = tc.width as usize;
                    let h = (crop_h.min(tc.height) as usize).max(1);
                    let row_bytes = w * 4;
                    let mut cropped = frame0[..h * row_bytes].to_vec();
                    // Clean any 4x4 block-compression magenta fringe on the bottom 2 rows
                    if h >= 3 {
                        for y in (h - 2)..h {
                            for x in 0..w {
                                let o = (y * w + x) * 4;
                                let (r, g, b) = (cropped[o], cropped[o + 1], cropped[o + 2]);
                                if r >= 190 && b >= 190 && g <= 95 {
                                    let src = ((y - 1) * w + x) * 4;
                                    let px = [
                                        cropped[src],
                                        cropped[src + 1],
                                        cropped[src + 2],
                                        cropped[src + 3],
                                    ];
                                    cropped[o..o + 4].copy_from_slice(&px);
                                }
                            }
                        }
                    }
                    let img = Image {
                        bytes: cropped,
                        width: w as u16,
                        height: h as u16,
                    };
                    let tex = Texture2D::from_image(&img);
                    tex.set_filter(FilterMode::Linear);
                    Some(tex)
                });
            self.ui_hd_textures.insert(key.clone(), loaded);
        }
        self.ui_hd_textures.get(&key).and_then(|o| o.clone())
    }

    pub fn get_eob(&mut self, pak: &PakArchive, full_path: &str) -> Option<&EobObject> {
        if !self.eob_cache.contains_key(full_path) {
            let loaded = pak
                .read_path(full_path)
                .and_then(|raw| EobObject::parse(&raw, full_path));
            if let Some(ref e) = loaded {
                self.eob_id_map.insert(e.id, full_path.to_string());
            }
            self.eob_cache.insert(full_path.to_string(), loaded);
        }
        self.eob_cache.get(full_path).and_then(|o| o.as_ref())
    }

    pub fn register_catalog(&mut self, pak: &PakArchive, catalog: &[String]) {
        let mut idle = Vec::new();
        for entry in catalog {
            let full = format!("sprites/export/{}.eob", entry);
            if let Some(obj) = self.get_eob(pak, &full) {
                for a in obj.anims.iter().filter(|a| a.name.to_ascii_lowercase().contains("idle")) {
                    idle.push(if obj.dir.is_empty() { a.tc_file.clone() } else { format!("{}/{}", obj.dir, a.tc_file) });
                }
            }
        }
        // Decode the visible (idle) state of every map object during level load, so large HD
        // overrides don't cause a hitch the first time an object scrolls into view.
        // Headless (test) assets have no GL context, so texture creation must be skipped there.
        if self.hd_material.is_none() {
            return;
        }
        for p in idle {
            let _ = self.get_sprite(pak, &p);
        }
    }

    pub fn eob_path_by_id(&self, eob_id: u32) -> Option<&str> {
        self.eob_id_map.get(&eob_id).map(|s| s.as_str())
    }
}

#[inline]
fn catmull_rom_weight(t: f32) -> f32 {
    let t = t.abs();
    if t <= 1.0 {
        1.5 * t * t * t - 2.5 * t * t + 1.0
    } else if t < 2.0 {
        -0.5 * t * t * t + 2.5 * t * t - 4.0 * t + 2.0
    } else {
        0.0
    }
}

#[inline]
fn portrait_hash_noise(ix: i32, iy: i32) -> f32 {
    let n = (ix.wrapping_mul(374_761_393).wrapping_add(iy.wrapping_mul(668_265_263)))
        ^ ((ix.wrapping_mul(1_274_126_177)) >> 13);
    ((n as u32) & 0xFFFF) as f32 / 65535.0
}

#[inline]
fn portrait_val_noise(x: f32, y: f32) -> f32 {
    let ix = x.floor() as i32;
    let iy = y.floor() as i32;
    let fx = x - ix as f32;
    let fy = y - iy as f32;
    let u = fx * fx * (3.0 - 2.0 * fx);
    let v = fy * fy * (3.0 - 2.0 * fy);
    let a = portrait_hash_noise(ix, iy);
    let b = portrait_hash_noise(ix + 1, iy);
    let c = portrait_hash_noise(ix, iy + 1);
    let d = portrait_hash_noise(ix + 1, iy + 1);
    (a * (1.0 - u) + b * u) * (1.0 - v) + (c * (1.0 - u) + d * u) * v
}

/// Restores an original `176x208` RedLynx live-action studio cutout from `images/menu/soldier_faces/big/*.tc`
/// into a crisp `192x240` authentic 1944 WWII archival dossier photograph:
/// - 15th-85th percentile head-core bust auto-framing (ignores protruding rifle barrels)
/// - Premultiplied ARGB4444 edge-preserving bilateral de-banding (removes 4-bit color steps without blurring)
/// - Catmull-Rom bicubic resample + subtle photographic unsharp mask
/// - Organic 2-octave value-noise darkroom studio canvas + soft contact shadow + warm archival WWII film grade
/// - Subtle deterministic 1940s silver-halide film grain (zero AI-generated smoothness!)
pub fn restore_authentic_soldier_portrait(tc: &TcImage, is_axis: bool) -> Image {
    let w = tc.width as usize;
    let h = tc.height as usize;
    let out_w = 192usize;
    let out_h = 240usize;
    let Some(rgba) = tc.frames.first() else {
        return Image {
            bytes: vec![32u8; out_w * out_h * 4],
            width: out_w as u16,
            height: out_h as u16,
        };
    };

    // 1) Detect opaque silhouette vertical span & 15th-85th percentile head core
    let mut top_y = h;
    let mut bot_y = 0usize;
    for y in 0..h {
        for x in 0..w {
            if rgba[(y * w + x) * 4 + 3] >= 96 {
                if y < top_y {
                    top_y = y;
                }
                if y > bot_y {
                    bot_y = y;
                }
            }
        }
    }
    if top_y >= bot_y {
        top_y = 0;
        bot_y = h.saturating_sub(1);
    }
    let sil_h = (bot_y - top_y).max(32);
    let head_end = h.min(top_y + ((sil_h as f32 * 0.30) as usize).max(36));
    let mut xs_band: Vec<usize> = Vec::with_capacity(2048);
    for y in top_y..head_end {
        for x in 0..w {
            if rgba[(y * w + x) * 4 + 3] >= 128 {
                xs_band.push(x);
            }
        }
    }
    let (head_cx, head_core_w) = if !xs_band.is_empty() {
        xs_band.sort_unstable();
        let n = xs_band.len();
        let p15 = xs_band[(n as f32 * 0.15) as usize];
        let p50 = xs_band[n / 2];
        let p85 = xs_band[((n as f32 * 0.85) as usize).min(n - 1)];
        (p50 as f32, (p85.saturating_sub(p15)).max(24) as f32)
    } else {
        (w as f32 * 0.5, 48.0)
    };

    let mut crop_w = (head_core_w * 2.55).clamp(96.0, 142.0).min(w as f32);
    let aspect_h_over_w = out_h as f32 / out_w as f32;
    let mut crop_h = crop_w * aspect_h_over_w;
    if crop_h > h as f32 * 0.90 {
        crop_h = h as f32 * 0.90;
        crop_w = (crop_h / aspect_h_over_w).min(w as f32);
    }
    let crop_x0 = (head_cx - crop_w * 0.5).clamp(0.0, (w as f32 - crop_w).max(0.0));
    let crop_y0 = (top_y as f32 - crop_h * 0.09).clamp(0.0, (h as f32 - crop_h).max(0.0));

    // 2) Premultiplied float RGBA + gentle bilateral de-banding of 4-bit ARGB4444 quantization steps
    let mut src_f = vec![0.0f32; w * h * 4];
    for i in 0..(w * h) {
        let a = rgba[i * 4 + 3] as f32 / 255.0;
        src_f[i * 4] = rgba[i * 4] as f32 * a;
        src_f[i * 4 + 1] = rgba[i * 4 + 1] as f32 * a;
        src_f[i * 4 + 2] = rgba[i * 4 + 2] as f32 * a;
        src_f[i * 4 + 3] = a;
    }
    let mut deband = src_f.clone();
    for y in 1..h.saturating_sub(1) {
        for x in 1..w.saturating_sub(1) {
            let i = (y * w + x) * 4;
            if src_f[i + 3] < 0.85 {
                continue;
            }
            let (r0, g0, b0) = (src_f[i], src_f[i + 1], src_f[i + 2]);
            let (mut sr, mut sg, mut sb, mut sw_acc) = (r0 * 2.2, g0 * 2.2, b0 * 2.2, 2.2f32);
            for dy in -1isize..=1 {
                for dx in -1isize..=1 {
                    if dx == 0 && dy == 0 {
                        continue;
                    }
                    let ni = (((y as isize + dy) as usize) * w + (x as isize + dx) as usize) * 4;
                    if src_f[ni + 3] < 0.85 {
                        continue;
                    }
                    let dr = src_f[ni] - r0;
                    let dg = src_f[ni + 1] - g0;
                    let db = src_f[ni + 2] - b0;
                    let dist2 = dr * dr + dg * dg + db * db;
                    if dist2 < 750.0 {
                        let wt = (-dist2 / 320.0).exp() * if dx * dy == 0 { 0.70 } else { 0.45 };
                        sr += src_f[ni] * wt;
                        sg += src_f[ni + 1] * wt;
                        sb += src_f[ni + 2] * wt;
                        sw_acc += wt;
                    }
                }
            }
            deband[i] = sr / sw_acc;
            deband[i + 1] = sg / sw_acc;
            deband[i + 2] = sb / sw_acc;
        }
    }

    // 3) Catmull-Rom bicubic resample from cropped window to out_w x out_h
    let mut fg_r = vec![0.0f32; out_w * out_h];
    let mut fg_g = vec![0.0f32; out_w * out_h];
    let mut fg_b = vec![0.0f32; out_w * out_h];
    let mut fg_a = vec![0.0f32; out_w * out_h];

    let max_xi = w as isize - 1;
    let max_yi = h as isize - 1;
    for oy in 0..out_h {
        let sy = crop_y0 + (oy as f32 + 0.5) * (crop_h / out_h as f32) - 0.5;
        let iy = sy.floor() as isize;
        let fy = sy - iy as f32;
        let wy = [
            catmull_rom_weight(fy + 1.0),
            catmull_rom_weight(fy),
            catmull_rom_weight(fy - 1.0),
            catmull_rom_weight(fy - 2.0),
        ];
        let ys = [
            (iy - 1).clamp(0, max_yi) as usize,
            iy.clamp(0, max_yi) as usize,
            (iy + 1).clamp(0, max_yi) as usize,
            (iy + 2).clamp(0, max_yi) as usize,
        ];
        for ox in 0..out_w {
            let sx = crop_x0 + (ox as f32 + 0.5) * (crop_w / out_w as f32) - 0.5;
            let ix = sx.floor() as isize;
            let fx = sx - ix as f32;
            let wx = [
                catmull_rom_weight(fx + 1.0),
                catmull_rom_weight(fx),
                catmull_rom_weight(fx - 1.0),
                catmull_rom_weight(fx - 2.0),
            ];
            let xs = [
                (ix - 1).clamp(0, max_xi) as usize,
                ix.clamp(0, max_xi) as usize,
                (ix + 1).clamp(0, max_xi) as usize,
                (ix + 2).clamp(0, max_xi) as usize,
            ];
            let (mut rr, mut gg, mut bb, mut aa) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
            for j in 0..4 {
                let row_off = ys[j] * w;
                let wj = wy[j];
                for k in 0..4 {
                    let wt = wj * wx[k];
                    let idx = (row_off + xs[k]) * 4;
                    rr += deband[idx] * wt;
                    gg += deband[idx + 1] * wt;
                    bb += deband[idx + 2] * wt;
                    aa += deband[idx + 3] * wt;
                }
            }
            let aa = aa.clamp(0.0, 1.0);
            let o = oy * out_w + ox;
            if aa > 0.02 {
                let inv = 1.0 / aa.max(0.05);
                fg_r[o] = (rr * inv).clamp(0.0, 255.0);
                fg_g[o] = (gg * inv).clamp(0.0, 255.0);
                fg_b[o] = (bb * inv).clamp(0.0, 255.0);
            }
            fg_a[o] = aa;
        }
    }

    // 4) Composite onto organic WWII archival darkroom backdrop + unsharp + film grade + silver-halide grain
    let mut bytes = vec![255u8; out_w * out_h * 4];
    for oy in 0..out_h {
        let ny = (oy as f32 + 0.5) / out_h as f32;
        for ox in 0..out_w {
            let nx = (ox as f32 + 0.5) / out_w as f32;
            let o = oy * out_w + ox;

            let dx = (nx - 0.50) * 1.15;
            let dy = (ny - 0.38) * 1.05;
            let rad = (dx * dx + dy * dy).sqrt();
            let glow = (1.0 - rad * 1.05).max(0.0);
            let mottle = (portrait_val_noise(ox as f32 * 0.045, oy as f32 * 0.045) * 0.65
                + portrait_val_noise(ox as f32 * 0.12 + 19.3, oy as f32 * 0.12 + 7.1) * 0.35
                - 0.5)
                * 18.0;

            let (mut bg_r, mut bg_g, mut bg_b) = if is_axis {
                (
                    44.0 + glow * 50.0 + mottle,
                    47.0 + glow * 52.0 + mottle,
                    42.0 + glow * 44.0 + mottle,
                )
            } else {
                (
                    58.0 + glow * 62.0 + mottle,
                    53.0 + glow * 54.0 + mottle,
                    39.0 + glow * 38.0 + mottle,
                )
            };

            let a = fg_a[o];
            let sh_a = if oy >= 3 && ox >= 5 {
                fg_a[(oy - 3) * out_w + (ox - 5)] * (1.0 - a) * 0.38
            } else {
                0.0
            };
            bg_r *= 1.0 - sh_a;
            bg_g *= 1.0 - sh_a;
            bg_b *= 1.0 - sh_a;

            let (mut cr, mut cg, mut cb) = if a > 0.01 {
                let (mut r, mut g, mut b) = (fg_r[o], fg_g[o], fg_b[o]);
                if ox >= 1 && ox + 1 < out_w && oy >= 1 && oy + 1 < out_h && a > 0.70 {
                    // Alpha-masked unsharp mask: substitute center RGB for transparent neighbors (zero silhouette halo!)
                    let nbs = [o - 1, o + 1, o - out_w, o + out_w];
                    let (mut br, mut bg, mut bb) = (0.0f32, 0.0f32, 0.0f32);
                    for &ni in &nbs {
                        if fg_a[ni] > 0.70 {
                            br += fg_r[ni];
                            bg += fg_g[ni];
                            bb += fg_b[ni];
                        } else {
                            br += r;
                            bg += g;
                            bb += b;
                        }
                    }
                    br *= 0.25;
                    bg *= 0.25;
                    bb *= 0.25;
                    r = (r + (r - br) * 0.40).clamp(0.0, 255.0);
                    g = (g + (g - bg) * 0.40).clamp(0.0, 255.0);
                    b = (b + (b - bb) * 0.40).clamp(0.0, 255.0);
                }
                let lum = 0.299 * r + 0.587 * g + 0.114 * b;
                r = r * 0.84 + lum * 0.16;
                g = g * 0.84 + lum * 0.16;
                b = b * 0.84 + lum * 0.16;
                r = (r - 128.0) * 1.07 + 128.0 + 4.0;
                g = (g - 128.0) * 1.06 + 128.0 + 1.5;
                b = (b - 128.0) * 1.04 + 128.0 - 4.5;
                let aa = ((a - 0.06) / 0.88).clamp(0.0, 1.0);
                (
                    r * aa + bg_r * (1.0 - aa),
                    g * aa + bg_g * (1.0 - aa),
                    b * aa + bg_b * (1.0 - aa),
                )
            } else {
                (bg_r, bg_g, bg_b)
            };

            let vig = 1.0 - ((rad - 0.46) * 0.44).max(0.0);
            cr *= vig;
            cg *= vig;
            cb *= vig;

            let grain = (portrait_hash_noise(ox as i32, oy as i32) - 0.5) * 8.5;
            let p = o * 4;
            bytes[p] = (cr + grain).clamp(0.0, 255.0) as u8;
            bytes[p + 1] = (cg + grain).clamp(0.0, 255.0) as u8;
            bytes[p + 2] = (cb + grain * 0.9).clamp(0.0, 255.0) as u8;
            bytes[p + 3] = 255;
        }
    }

    Image {
        bytes,
        width: out_w as u16,
        height: out_h as u16,
    }
}

/// Restores an original RedLynx studio weapon photograph (`images/gear_pics/b_guns/*.tc` or `gear_pics/*.tc`)
/// into a razor-sharp `240x88` transparent RGBA image:
/// - Auto-trims alpha bounds and aspect-fits cleanly with subtle padding
/// - Premultiplied ARGB4444 bilateral de-banding + Catmull-Rom bicubic upscale
/// - Photographic unsharp mask + subtle metal/wood contrast lift + natural soft drop shadow
pub fn restore_authentic_weapon_card(tc: &TcImage) -> Image {
    let w = tc.width as usize;
    let h = tc.height as usize;
    let out_w = 240usize;
    let out_h = 88usize;
    let Some(rgba) = tc.frames.first() else {
        return Image {
            bytes: vec![0u8; out_w * out_h * 4],
            width: out_w as u16,
            height: out_h as u16,
        };
    };

    // 1) Tight alpha bounding box
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0usize, 0usize);
    for y in 0..h {
        for x in 0..w {
            if rgba[(y * w + x) * 4 + 3] >= 48 {
                if x < x0 {
                    x0 = x;
                }
                if x > x1 {
                    x1 = x;
                }
                if y < y0 {
                    y0 = y;
                }
                if y > y1 {
                    y1 = y;
                }
            }
        }
    }
    if x0 >= x1 || y0 >= y1 {
        x0 = 0;
        y0 = 0;
        x1 = w.saturating_sub(1);
        y1 = h.saturating_sub(1);
    }
    let bw = (x1 - x0 + 1).max(1) as f32;
    let bh = (y1 - y0 + 1).max(1) as f32;

    // 2) Premultiplied float RGBA + gentle ARGB4444 bilateral de-banding
    let mut src_f = vec![0.0f32; w * h * 4];
    for i in 0..(w * h) {
        let a = rgba[i * 4 + 3] as f32 / 255.0;
        src_f[i * 4] = rgba[i * 4] as f32 * a;
        src_f[i * 4 + 1] = rgba[i * 4 + 1] as f32 * a;
        src_f[i * 4 + 2] = rgba[i * 4 + 2] as f32 * a;
        src_f[i * 4 + 3] = a;
    }
    let mut deband = src_f.clone();
    for y in 1..h.saturating_sub(1) {
        for x in 1..w.saturating_sub(1) {
            let i = (y * w + x) * 4;
            if src_f[i + 3] < 0.80 {
                continue;
            }
            let (r0, g0, b0) = (src_f[i], src_f[i + 1], src_f[i + 2]);
            let (mut sr, mut sg, mut sb, mut sw_acc) = (r0 * 2.6, g0 * 2.6, b0 * 2.6, 2.6f32);
            for dy in -1isize..=1 {
                for dx in -1isize..=1 {
                    if dx == 0 && dy == 0 {
                        continue;
                    }
                    let ni = (((y as isize + dy) as usize) * w + (x as isize + dx) as usize) * 4;
                    if src_f[ni + 3] < 0.80 {
                        continue;
                    }
                    let dr = src_f[ni] - r0;
                    let dg = src_f[ni + 1] - g0;
                    let db = src_f[ni + 2] - b0;
                    let dist2 = dr * dr + dg * dg + db * db;
                    if dist2 < 620.0 {
                        let wt = (-dist2 / 260.0).exp() * if dx * dy == 0 { 0.65 } else { 0.40 };
                        sr += src_f[ni] * wt;
                        sg += src_f[ni + 1] * wt;
                        sb += src_f[ni + 2] * wt;
                        sw_acc += wt;
                    }
                }
            }
            deband[i] = sr / sw_acc;
            deband[i + 1] = sg / sw_acc;
            deband[i + 2] = sb / sw_acc;
        }
    }

    // 3) Aspect-correct fit into out_w x out_h with Catmull-Rom bicubic resample
    let avail_w = out_w as f32 * 0.88;
    let avail_h = out_h as f32 * 0.82;
    let scale = (avail_w / bw).min(avail_h / bh);
    let ox_start = (out_w as f32 - bw * scale) * 0.5;
    let oy_start = (out_h as f32 - bh * scale) * 0.5;

    let mut fg_r = vec![0.0f32; out_w * out_h];
    let mut fg_g = vec![0.0f32; out_w * out_h];
    let mut fg_b = vec![0.0f32; out_w * out_h];
    let mut fg_a = vec![0.0f32; out_w * out_h];

    let wi = w as isize;
    let hi = h as isize;
    for oy in 0..out_h {
        let sy = y0 as f32 + (oy as f32 + 0.5 - oy_start) / scale - 0.5;
        if sy < -1.5 || sy > h as f32 + 0.5 {
            continue;
        }
        let iy = sy.floor() as isize;
        let fy = sy - iy as f32;
        let wy = [
            catmull_rom_weight(fy + 1.0),
            catmull_rom_weight(fy),
            catmull_rom_weight(fy - 1.0),
            catmull_rom_weight(fy - 2.0),
        ];
        let ys = [iy - 1, iy, iy + 1, iy + 2];
        for ox in 0..out_w {
            let sx = x0 as f32 + (ox as f32 + 0.5 - ox_start) / scale - 0.5;
            if sx < -1.5 || sx > w as f32 + 0.5 {
                continue;
            }
            let ix = sx.floor() as isize;
            let fx = sx - ix as f32;
            let wx = [
                catmull_rom_weight(fx + 1.0),
                catmull_rom_weight(fx),
                catmull_rom_weight(fx - 1.0),
                catmull_rom_weight(fx - 2.0),
            ];
            let xs = [ix - 1, ix, ix + 1, ix + 2];
            let (mut rr, mut gg, mut bb, mut aa) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
            for j in 0..4 {
                let y_s = ys[j];
                if y_s < 0 || y_s >= hi {
                    continue; // Transparent outside source bounds (prevents border smear on edge-touching guns!)
                }
                let row_off = (y_s as usize) * w;
                let wj = wy[j];
                for k in 0..4 {
                    let x_s = xs[k];
                    if x_s < 0 || x_s >= wi {
                        continue;
                    }
                    let wt = wj * wx[k];
                    let idx = (row_off + x_s as usize) * 4;
                    rr += deband[idx] * wt;
                    gg += deband[idx + 1] * wt;
                    bb += deband[idx + 2] * wt;
                    aa += deband[idx + 3] * wt;
                }
            }
            let aa = aa.clamp(0.0, 1.0);
            let o = oy * out_w + ox;
            if aa > 0.03 {
                let inv = 1.0 / aa.max(0.06);
                fg_r[o] = (rr * inv).clamp(0.0, 255.0);
                fg_g[o] = (gg * inv).clamp(0.0, 255.0);
                fg_b[o] = (bb * inv).clamp(0.0, 255.0);
            }
            fg_a[o] = aa;
        }
    }

    // 4) Alpha-masked unsharp mask + wood/metal contrast + natural soft drop-shadow
    let mut bytes = vec![0u8; out_w * out_h * 4];
    for oy in 0..out_h {
        for ox in 0..out_w {
            let o = oy * out_w + ox;
            let a = fg_a[o];
            let sh_a = if oy >= 4 && ox >= 3 {
                fg_a[(oy - 4) * out_w + (ox - 3)] * 0.55
            } else {
                0.0
            };
            let p = o * 4;
            if a > 0.04 {
                let (mut r, mut g, mut b) = (fg_r[o], fg_g[o], fg_b[o]);
                if ox >= 1 && ox + 1 < out_w && oy >= 1 && oy + 1 < out_h && a > 0.65 {
                    let nbs = [o - 1, o + 1, o - out_w, o + out_w];
                    let (mut br, mut bg, mut bb) = (0.0f32, 0.0f32, 0.0f32);
                    for &ni in &nbs {
                        if fg_a[ni] > 0.65 {
                            br += fg_r[ni];
                            bg += fg_g[ni];
                            bb += fg_b[ni];
                        } else {
                            br += r;
                            bg += g;
                            bb += b;
                        }
                    }
                    br *= 0.25;
                    bg *= 0.25;
                    bb *= 0.25;
                    r = (r + (r - br) * 0.55).clamp(0.0, 255.0);
                    g = (g + (g - bg) * 0.55).clamp(0.0, 255.0);
                    b = (b + (b - bb) * 0.55).clamp(0.0, 255.0);
                }
                r = ((r - 110.0) * 1.12 + 124.0).clamp(0.0, 255.0);
                g = ((g - 110.0) * 1.12 + 122.0).clamp(0.0, 255.0);
                b = ((b - 110.0) * 1.10 + 116.0).clamp(0.0, 255.0);
                let aa = ((a - 0.05) / 0.85).clamp(0.0, 1.0);
                let out_a = aa + sh_a * (1.0 - aa);
                if out_a > 0.001 {
                    bytes[p] = ((r * aa) / out_a).clamp(0.0, 255.0) as u8;
                    bytes[p + 1] = ((g * aa) / out_a).clamp(0.0, 255.0) as u8;
                    bytes[p + 2] = ((b * aa) / out_a).clamp(0.0, 255.0) as u8;
                    bytes[p + 3] = (out_a * 255.0).clamp(0.0, 255.0) as u8;
                }
            } else if sh_a > 0.02 {
                bytes[p] = 8;
                bytes[p + 1] = 8;
                bytes[p + 2] = 6;
                bytes[p + 3] = (sh_a * 255.0).clamp(0.0, 255.0) as u8;
            }
        }
    }

    Image {
        bytes,
        width: out_w as u16,
        height: out_h as u16,
    }
}
