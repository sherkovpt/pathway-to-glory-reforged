//! Offline HD texture pipeline. Run by the launcher through `PathwayToGloryReforged.exe --generate-hd`
//! (see `cli.rs`), or as an ignored dev test:
//!
//! 1. collects every terrain texture, map-object sprite, vehicle and soldier sprite used by the 26 levels;
//! 2. exports each `.tc` frame as a padded PNG (wrap-padded for tiling terrain, colour-bled for
//!    sprites so the upscaler never sees black behind transparent pixels);
//! 3. upscales the colour 4x with Real-ESRGAN (`tools/realesrgan/realesrgan-ncnn-vulkan.exe`);
//! 4. upscales the alpha mask separately (bicubic + edge contrast — crisp silhouettes, no hallucinated
//!    detail), recombines and writes `assets_hd/overrides/<tc path without .tc>[_fN].png`, which the
//!    game loads automatically at the original world scale.
//!
//! ```text
//! PTG_HD_MODE=count cargo test --release hd_pipeline -- --ignored --nocapture
//! PTG_HD_MODE=run   PTG_HD_WORK=<tmp dir> cargo test --release hd_pipeline -- --ignored --nocapture
//! ```
//! Optional: `PTG_HD_FILTER=tree,sandbag` / `PTG_HD_EXCLUDE=...` (substring filters),
//! `PTG_HD_LIST=1` (print each file), `PTG_HD_LIMIT=20` (max files still to do per run — loop runs to process in batches),
//! `PTG_HD_MODEL=realesrgan-x4plus`, `PTG_HD_OUT=<dir>` (default `../assets_hd/overrides`).
//! Already-generated overrides are skipped, so an interrupted run can simply be restarted.

use crate::assets::eob::EobObject;
use crate::assets::gamedata::GameDatabase;
use crate::assets::pak::PakArchive;
use crate::assets::tc::TcImage;
use crate::assets::tee::TeeLevel;
use macroquad::prelude::{Image, ImageFormat};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

const SCALE: usize = 4;
const VEHICLE_EOBS: &[&str] = &[
    "ger/ger_88mmgun", "ger/ger_armouredcar/ger_armouredcar_mb", "ger/ger_armouredcar/ger_armouredcar_tu",
    "ger/ger_assaulttank/ger_assaulttank_mb", "ger/ger_assaulttank/ger_assaulttank_tu", "ger/ger_halftrack",
    "ger/ger_heavymg", "ger/ger_heavytank/ger_heavytank_mb", "ger/ger_heavytank/ger_heavytank_tu", "ger/ger_jeep",
    "ger/ger_mediumtank/ger_mediumtank_mb", "ger/ger_mediumtank/ger_mediumtank_tu", "ger/ger_mortar", "ger/ger_truck",
    "usa/us_antitankgun", "usa/us_armouredcar/us_armouredcar_mb", "usa/us_armouredcar/us_armouredcar_tu",
    "usa/us_halftrack", "usa/us_heavymg", "usa/us_heavytank/us_heavytank_mb", "usa/us_heavytank/us_heavytank_tu",
    "usa/us_jeep", "usa/us_mediumtank/us_mediumtank_mb", "usa/us_mediumtank/us_mediumtank_tu", "usa/us_mortar",
];

const SOLDIER_EOBS: &[&str] = &[
    "ger_soldier/ger_officer", "ger_soldier/ger_scientist", "ger_soldier/ger_soldier_2",
    "ita_soldier/ita_soldier", "us_soldier/us_soldier_2",
];

fn collect_tc_paths(pak: &PakArchive, db: &GameDatabase) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let mut eobs = BTreeSet::new();
    let mut files: Vec<String> = db.sp_missions.iter().map(|m| m.level_file.clone()).collect();
    files.extend(db.mp_maps.iter().map(|m| m.level_file.clone()));
    for f in files {
        let Some(raw) = pak.read_path(&format!("levels/{}", f)) else { continue };
        let Some(lvl) = TeeLevel::parse(&f, &raw) else { continue };
        for (i, t) in lvl.textures.iter().enumerate() {
            if !lvl.is_collision_or_meta_tex(i) {
                out.insert(t.clone());
            }
        }
        for c in &lvl.object_catalog {
            eobs.insert(format!("sprites/export/{}.eob", c));
        }
    }
    for v in VEHICLE_EOBS {
        eobs.insert(format!("sprites/export/moving_objects/{}.eob", v));
    }
    for v in SOLDIER_EOBS {
        eobs.insert(format!("sprites/export/soldiers/{}.eob", v));
    }
    for e in eobs {
        let Some(raw) = pak.read_path(&e) else { continue };
        let Some(obj) = EobObject::parse(&raw, &e) else { continue };
        for a in &obj.anims {
            let p = if obj.dir.is_empty() { a.tc_file.clone() } else { format!("{}/{}", obj.dir, a.tc_file) };
            if pak.has_path(&p) {
                out.insert(p);
            }
        }
    }
    out
}

fn override_path(root: &Path, tc: &str, frame: usize) -> PathBuf {
    let stem = tc.strip_suffix(".tc").unwrap_or(tc);
    if frame == 0 {
        root.join(format!("{}.png", stem))
    } else {
        root.join(format!("{}_f{}.png", stem, frame))
    }
}

/// Fills RGB under transparent pixels with the colour of nearby opaque pixels (edge bleeding).
fn bleed(rgba: &mut [u8], w: usize, h: usize) {
    // Only fully transparent texels are recoloured; semi-transparent ones (baked shadows, dithered
    // foliage) keep their real colour.
    let mut filled: Vec<bool> = (0..w * h).map(|i| rgba[i * 4 + 3] >= 8).collect();
    for _ in 0..12 {
        let prev = filled.clone();
        let mut changed = false;
        for y in 0..h {
            for x in 0..w {
                let i = y * w + x;
                if prev[i] {
                    continue;
                }
                let (mut r, mut g, mut b, mut n) = (0u32, 0u32, 0u32, 0u32);
                for (dx, dy) in [(-1i32, 0i32), (1, 0), (0, -1), (0, 1), (-1, -1), (1, 1), (-1, 1), (1, -1)] {
                    let (nx, ny) = (x as i32 + dx, y as i32 + dy);
                    if nx < 0 || ny < 0 || nx >= w as i32 || ny >= h as i32 {
                        continue;
                    }
                    let j = ny as usize * w + nx as usize;
                    if prev[j] {
                        r += rgba[j * 4] as u32;
                        g += rgba[j * 4 + 1] as u32;
                        b += rgba[j * 4 + 2] as u32;
                        n += 1;
                    }
                }
                #[allow(clippy::manual_checked_ops)]
                if n > 0 {
                    rgba[i * 4] = (r / n) as u8;
                    rgba[i * 4 + 1] = (g / n) as u8;
                    rgba[i * 4 + 2] = (b / n) as u8;
                    filled[i] = true;
                    changed = true;
                }
            }
        }
        if !changed {
            break;
        }
    }
    // Anything still unfilled gets the mean opaque colour.
    let (mut r, mut g, mut b, mut n) = (0u64, 0u64, 0u64, 0u64);
    for i in 0..w * h {
        if filled[i] {
            r += rgba[i * 4] as u64;
            g += rgba[i * 4 + 1] as u64;
            b += rgba[i * 4 + 2] as u64;
            n += 1;
        }
    }
    let n = n.max(1);
    for i in 0..w * h {
        if !filled[i] {
            rgba[i * 4] = (r / n) as u8;
            rgba[i * 4 + 1] = (g / n) as u8;
            rgba[i * 4 + 2] = (b / n) as u8;
        }
    }
}

fn catmull(t: f32) -> f32 {
    let t = t.abs();
    if t <= 1.0 {
        1.5 * t * t * t - 2.5 * t * t + 1.0
    } else if t < 2.0 {
        -0.5 * t * t * t + 2.5 * t * t - 4.0 * t + 2.0
    } else {
        0.0
    }
}

/// Bicubic 4x upscale of the alpha channel with a mild edge-contrast curve.
fn upscale_alpha(alpha: &[u8], w: usize, h: usize) -> Vec<u8> {
    let (ow, oh) = (w * SCALE, h * SCALE);
    let mut out = vec![0u8; ow * oh];
    let sample = |x: i32, y: i32| alpha[(y.clamp(0, h as i32 - 1) as usize) * w + x.clamp(0, w as i32 - 1) as usize] as f32;
    for oy in 0..oh {
        let sy = (oy as f32 + 0.5) / SCALE as f32 - 0.5;
        let iy = sy.floor() as i32;
        let fy = sy - iy as f32;
        for ox in 0..ow {
            let sx = (ox as f32 + 0.5) / SCALE as f32 - 0.5;
            let ix = sx.floor() as i32;
            let fx = sx - ix as f32;
            let mut acc = 0.0;
            for m in -1..=2 {
                let wy = catmull(m as f32 - fy);
                for n in -1..=2 {
                    acc += sample(ix + n, iy + m) * catmull(n as f32 - fx) * wy;
                }
            }
            let a = (acc / 255.0).clamp(0.0, 1.0);
            // Mild contrast around 0.5 only: hard edges get crisper while genuine partial alpha
            // (baked soft shadows, smoke, glass) is preserved instead of being thresholded away.
            let t = ((a - 0.5) * 1.25 + 0.5).clamp(0.0, 1.0);
            out[oy * ow + ox] = (t * 255.0 + 0.5) as u8;
        }
    }
    out
}

/// Bicubic 4x upscale of one channel (`stride` bytes per pixel, channel `c`); wraps for tiling terrain.
fn upscale_channel(src: &[u8], w: usize, h: usize, stride: usize, c: usize, wrap: bool) -> Vec<f32> {
    let (ow, oh) = (w * SCALE, h * SCALE);
    let mut out = vec![0f32; ow * oh];
    let idx = |v: i32, n: usize| if wrap { v.rem_euclid(n as i32) as usize } else { v.clamp(0, n as i32 - 1) as usize };
    for oy in 0..oh {
        let sy = (oy as f32 + 0.5) / SCALE as f32 - 0.5;
        let iy = sy.floor() as i32;
        let fy = sy - iy as f32;
        for ox in 0..ow {
            let sx = (ox as f32 + 0.5) / SCALE as f32 - 0.5;
            let ix = sx.floor() as i32;
            let fx = sx - ix as f32;
            let mut acc = 0.0;
            for m in -1..=2 {
                let wy = catmull(m as f32 - fy);
                let row = idx(iy + m, h) * w;
                for n in -1..=2 {
                    acc += src[(row + idx(ix + n, w)) * stride + c] as f32 * catmull(n as f32 - fx) * wy;
                }
            }
            out[oy * ow + ox] = acc;
        }
    }
    out
}

struct Job {
    tc: String,
    frame: usize,
    w: usize,
    h: usize,
    pad: usize,
    alpha: Option<Vec<u8>>, // None => fully opaque
    rgba: Vec<u8>,          // colour-bled source frame (for the detail mix)
    tiling: bool,
}

fn write_png(path: &Path, w: usize, h: usize, rgba: Vec<u8>) {
    if let Some(d) = path.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    // macroquad's `export_png` flips rows (it is meant for upside-down screen captures), so
    // pre-flip to end up with a correctly oriented file.
    let row = w * 4;
    let mut flipped = vec![0u8; rgba.len()];
    for y in 0..h {
        flipped[y * row..(y + 1) * row].copy_from_slice(&rgba[(h - 1 - y) * row..(h - y) * row]);
    }
    Image { bytes: flipped, width: w as u16, height: h as u16 }.export_png(&path.to_string_lossy());
}

/// Settings for one HD generation run.
pub struct HdOptions {
    /// Folder holding `realesrgan-ncnn-vulkan.exe` and its `models/`.
    pub realesrgan_dir: PathBuf,
    /// Output root (`assets_hd/overrides`).
    pub out_root: PathBuf,
    /// Scratch folder (wiped at the start of every batch).
    pub work: PathBuf,
    pub model: String,
    pub filters: Vec<String>,
    pub excludes: Vec<String>,
    /// Max `.tc` files still to do in this batch.
    pub limit: usize,
    pub list: bool,
    pub verbose: bool,
    pub terrain_mix: f32,
    pub sprite_mix: f32,
    pub soldier_detail: f32,
    pub soldier_clamp: f32,
}

impl HdOptions {
    pub fn new(realesrgan_dir: PathBuf, out_root: PathBuf, work: PathBuf) -> Self {
        Self {
            realesrgan_dir,
            out_root,
            work,
            model: "realesrgan-x4plus".into(),
            filters: Vec::new(),
            excludes: Vec::new(),
            limit: usize::MAX,
            list: false,
            verbose: false,
            // Share of the Real-ESRGAN result (rest = bicubic original).
            terrain_mix: 0.3, // minimum ESRGAN share for terrain
            sprite_mix: 0.85,
            soldier_detail: 0.6,
            soldier_clamp: 16.0,
        }
    }
}

/// Progress of the whole set (not just one batch).
#[derive(Clone, Copy, Debug, Default)]
pub struct HdProgress {
    pub files_total: usize,
    pub frames_total: usize,
    pub frames_done: usize,
    /// Frames written by this call.
    pub written: usize,
    /// Real-ESRGAN work in padded source pixels (see [`frame_work`]), whole set and finished part.
    /// Image sizes vary a lot, so this predicts the remaining time better than the frame count.
    pub work_total: u64,
    pub work_done: u64,
}

/// Approximate Real-ESRGAN cost of one frame: its source pixels plus the export padding.
fn frame_work(path: &str, w: usize, h: usize) -> u64 {
    let pad = if path.starts_with("textures/") { 12 } else { 6 };
    ((w + pad * 2) * (h + pad * 2)) as u64
}

/// Counts the work and, unless `count_only`, upscales up to `opts.limit` files that are still missing.
/// Already-generated overrides are skipped, so calling this repeatedly processes everything in batches.
pub fn run(pak: &PakArchive, db: &GameDatabase, opts: &HdOptions, count_only: bool) -> Result<HdProgress, String> {
    let (filters, excludes, limit, out_root, model) = (&opts.filters, &opts.excludes, opts.limit, &opts.out_root, &opts.model);
    let (terrain_mix, sprite_mix, soldier_detail, soldier_clamp) = (opts.terrain_mix, opts.sprite_mix, opts.soldier_detail, opts.soldier_clamp);

    let mut paths: Vec<String> = collect_tc_paths(pak, db)
        .into_iter()
        .filter(|p| filters.is_empty() || filters.iter().any(|f| p.to_ascii_lowercase().contains(f)))
        .filter(|p| !excludes.iter().any(|f| p.to_ascii_lowercase().contains(f)))
        .collect();
    paths.sort();

    // Decode & count.
    let mut decoded = Vec::new();
    let (mut frames_total, mut px_total, mut todo_frames, mut frames_done) = (0usize, 0usize, 0usize, 0usize);
    let (mut work_total, mut work_done) = (0u64, 0u64);
    for p in &paths {
        let Some(tc) = pak.read_path(p).and_then(|r| TcImage::decode(&r)) else { continue };
        let nf = tc.frames.len();
        if opts.list {
            println!("  {} {}x{} x{}", p, tc.width, tc.height, nf);
        }
        frames_total += nf;
        px_total += nf * tc.width as usize * tc.height as usize;
        let work = nf as u64 * frame_work(p, tc.width as usize, tc.height as usize);
        work_total += work;
        let done = (0..nf).all(|f| override_path(out_root, p, f).is_file());
        if done {
            frames_done += nf;
            work_done += work;
        } else if decoded.len() < limit {
            todo_frames += nf;
            decoded.push((p.clone(), tc));
        }
    }
    println!(
        "HD pipeline: {} .tc files, {} frames, {:.1} Mpx source; this batch: {} files / {} frames",
        paths.len(), frames_total, px_total as f64 / 1e6, decoded.len(), todo_frames
    );
    let mut progress = HdProgress { files_total: paths.len(), frames_total, frames_done, written: 0, work_total, work_done };
    if count_only || decoded.is_empty() {
        return Ok(progress);
    }

    let work = &opts.work;
    let (dir_in, dir_out) = (work.join("in"), work.join("out"));
    let _ = std::fs::remove_dir_all(work);
    std::fs::create_dir_all(&dir_in).map_err(|e| format!("cannot create {}: {e}", dir_in.display()))?;
    std::fs::create_dir_all(&dir_out).map_err(|e| format!("cannot create {}: {e}", dir_out.display()))?;

    // Export padded RGB inputs.
    let mut jobs = Vec::new();
    for (p, tc) in &decoded {
        let (w, h) = (tc.width as usize, tc.height as usize);
        let is_terrain = p.starts_with("textures/");
        for (fi, frame) in tc.frames.iter().enumerate() {
            let opaque = frame.as_chunks::<4>().0.iter().all(|c| c[3] == 255);
            let tiling = is_terrain && opaque;
            let pad = if tiling { 12usize.min(w).min(h) } else { 6 };
            let (pw, ph) = (w + pad * 2, h + pad * 2);
            let mut src = frame.clone();
            if !opaque {
                bleed(&mut src, w, h);
            }
            let src_for_pad = src.clone();
            let src_ref = &src_for_pad;
            let mut padded = vec![0u8; pw * ph * 4];
            for y in 0..ph {
                for x in 0..pw {
                    let (sx, sy) = if tiling {
                        (((x + w * 4 - pad) % w), ((y + h * 4 - pad) % h))
                    } else {
                        ((x as i32 - pad as i32).clamp(0, w as i32 - 1) as usize, (y as i32 - pad as i32).clamp(0, h as i32 - 1) as usize)
                    };
                    let s = (sy * w + sx) * 4;
                    let d = (y * pw + x) * 4;
                    padded[d..d + 3].copy_from_slice(&src_ref[s..s + 3]);
                    padded[d + 3] = 255;
                }
            }
            let id = jobs.len();
            write_png(&dir_in.join(format!("{:06}.png", id)), pw, ph, padded);
            let alpha = if opaque { None } else { Some(frame.as_chunks::<4>().0.iter().map(|c| c[3]).collect()) };
            jobs.push(Job { tc: p.clone(), frame: fi, w, h, pad, alpha, rgba: src, tiling });
        }
    }
    println!("exported {} frames, running Real-ESRGAN ({})...", jobs.len(), model);

    let exe = opts.realesrgan_dir.join("realesrgan-ncnn-vulkan.exe");
    if !exe.is_file() {
        return Err(format!("Real-ESRGAN not found: {}", exe.display()));
    }
    let output = Command::new(&exe)
        .current_dir(&opts.realesrgan_dir)
        .arg("-i").arg(&dir_in)
        .arg("-o").arg(&dir_out)
        .arg("-n").arg(model)
        .arg("-s").arg("4")
        .arg("-f").arg("png")
        .output()
        .map_err(|e| format!("cannot run Real-ESRGAN: {e}"))?;
    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr);
        let tail: Vec<&str> = err.lines().rev().take(6).collect();
        return Err(format!(
            "Real-ESRGAN failed ({}). A GPU with Vulkan support is required. {}",
            output.status,
            tail.into_iter().rev().collect::<Vec<_>>().join(" | ")
        ));
    }

    // Recombine.
    let mut written = 0;
    for (id, j) in jobs.iter().enumerate() {
        let up = dir_out.join(format!("{:06}.png", id));
        let Ok(bytes) = std::fs::read(&up) else { continue };
        let Ok(img) = Image::from_file_with_format(&bytes, Some(ImageFormat::Png)) else { continue };
        let (uw, (ow, oh)) = (img.width as usize, (j.w * SCALE, j.h * SCALE));
        let off = j.pad * SCALE;
        let alpha_up = j.alpha.as_ref().map(|a| upscale_alpha(a, j.w, j.h));
        // Real-ESRGAN denoises fine grain (sand, grass, gravel) into flat "plastic" areas. Mixing in a
        // bicubic upscale of the original keeps the authentic grain while ESRGAN supplies crisp structure.
        let k = if j.tiling {
            // Adaptive: compare fine-detail energy of the ESRGAN result (box-downsampled to source
            // resolution) with the source. Structured textures (rock, roads) keep most of it -> pure
            // ESRGAN; grainy ones (sand, dirt) get flattened -> mix the original grain back in.
            let lap = |get: &dyn Fn(usize, usize) -> f32| {
                let mut e = 0.0f64;
                for y in 0..j.h {
                    for x in 0..j.w {
                        let (xl, xr, yu, yd) = ((x + j.w - 1) % j.w, (x + 1) % j.w, (y + j.h - 1) % j.h, (y + 1) % j.h);
                        let v = 4.0 * get(x, y) - get(xl, y) - get(xr, y) - get(x, yu) - get(x, yd);
                        e += v.abs() as f64;
                    }
                }
                e
            };
            let src_l = |x: usize, y: usize| {
                let i = (y * j.w + x) * 4;
                (j.rgba[i] as f32 + j.rgba[i + 1] as f32 + j.rgba[i + 2] as f32) / 3.0
            };
            let esr_l = |x: usize, y: usize| {
                let mut a = 0.0;
                for dy in 0..SCALE {
                    for dx in 0..SCALE {
                        let s = ((y * SCALE + dy + off) * uw + x * SCALE + dx + off) * 4;
                        a += img.bytes[s] as f32 + img.bytes[s + 1] as f32 + img.bytes[s + 2] as f32;
                    }
                }
                a / (3.0 * (SCALE * SCALE) as f32)
            };
            let ratio = (lap(&esr_l) / lap(&src_l).max(1.0)) as f32;
            ((ratio - 0.15) / 0.25).clamp(0.0, 1.0) * (1.0 - terrain_mix) + terrain_mix
        } else {
            sprite_mix
        };
        if opts.verbose {
            println!("  {} f{} mix={:.2}", j.tc, j.frame, k);
        }
        let bic: Vec<Vec<f32>> = (0..3).map(|c| upscale_channel(&j.rgba, j.w, j.h, 4, c, j.tiling)).collect();
        // Soldiers are tiny (~20 px tall): ESRGAN's colours drift (olive camo turns into black/yellow
        // stripes). Detail transfer keeps the original colours (bicubic base) and only borrows ESRGAN's
        // high-frequency luminance (edges, folds): out = bicubic + (esr - blur(esr)) * soldier_detail.
        let detail = if j.tc.contains("/soldiers/") {
            let lum: Vec<f32> = (0..uw * img.height as usize)
                .map(|i| (img.bytes[i * 4] as f32 + img.bytes[i * 4 + 1] as f32 + img.bytes[i * 4 + 2] as f32) / 3.0)
                .collect();
            let uh = img.height as usize;
            let r = SCALE as i32; // blur radius = one source texel
            let mut hb = vec![0f32; lum.len()];
            for y in 0..uh {
                for x in 0..uw {
                    let mut a = 0.0;
                    for dx in -r..=r {
                        a += lum[y * uw + (x as i32 + dx).clamp(0, uw as i32 - 1) as usize];
                    }
                    hb[y * uw + x] = a / (2 * r + 1) as f32;
                }
            }
            let mut hi = vec![0f32; ow * oh];
            for y in 0..oh {
                for x in 0..ow {
                    let (sx, sy) = (x + off, y + off);
                    let mut a = 0.0;
                    for dy in -r..=r {
                        a += hb[(sy as i32 + dy).clamp(0, uh as i32 - 1) as usize * uw + sx];
                    }
                    // Clamp: keep crisp edges, drop ESRGAN's invented high-contrast camo stripes.
                    hi[y * ow + x] = ((lum[sy * uw + sx] - a / (2 * r + 1) as f32) * soldier_detail).clamp(-soldier_clamp, soldier_clamp);
                }
            }
            Some(hi)
        } else {
            None
        };
        let mut out = vec![0u8; ow * oh * 4];
        for y in 0..oh {
            for x in 0..ow {
                let s = ((y + off) * uw + (x + off)) * 4;
                let d = (y * ow + x) * 4;
                for c in 0..3 {
                    let v = match &detail {
                        Some(hi) => bic[c][y * ow + x] + hi[y * ow + x],
                        None => img.bytes[s + c] as f32 * k + bic[c][y * ow + x] * (1.0 - k),
                    };
                    out[d + c] = v.round().clamp(0.0, 255.0) as u8;
                }
                out[d + 3] = alpha_up.as_ref().map(|a| a[y * ow + x]).unwrap_or(255);
            }
        }
        write_png(&override_path(out_root, &j.tc, j.frame), ow, oh, out);
        written += 1;
        progress.work_done += frame_work(&j.tc, j.w, j.h);
    }
    let _ = std::fs::remove_dir_all(work);
    progress.frames_done += written;
    progress.written = written;
    Ok(progress)
}

/// Dev entry point (environment-driven, see the module docs).
#[cfg(test)]
#[test]
#[ignore]
fn hd_pipeline() {
    let pak = PakArchive::locate_and_open().expect("data.pak");
    let db = GameDatabase::load(&pak);
    let env_list = |k: &str| -> Vec<String> {
        std::env::var(k)
            .ok()
            .map(|s| s.split(',').map(|t| t.trim().to_ascii_lowercase()).filter(|t| !t.is_empty()).collect())
            .unwrap_or_default()
    };
    let env_f = |k: &str, d: f32| std::env::var(k).ok().and_then(|s| s.parse().ok()).unwrap_or(d);
    let mut opts = HdOptions::new(
        PathBuf::from("../tools/realesrgan"),
        PathBuf::from(std::env::var("PTG_HD_OUT").unwrap_or_else(|_| "../assets_hd/overrides".into())),
        PathBuf::from(std::env::var("PTG_HD_WORK").unwrap_or_else(|_| std::env::temp_dir().join("ptg_hd_work").to_string_lossy().into_owned())),
    );
    if let Ok(m) = std::env::var("PTG_HD_MODEL") {
        opts.model = m;
    }
    opts.filters = env_list("PTG_HD_FILTER");
    opts.excludes = env_list("PTG_HD_EXCLUDE");
    opts.limit = std::env::var("PTG_HD_LIMIT").ok().and_then(|s| s.parse().ok()).unwrap_or(usize::MAX);
    opts.list = std::env::var("PTG_HD_LIST").is_ok();
    opts.verbose = std::env::var("PTG_HD_VERBOSE").is_ok();
    opts.terrain_mix = env_f("PTG_HD_TERRAIN_MIX", opts.terrain_mix);
    opts.sprite_mix = env_f("PTG_HD_SPRITE_MIX", opts.sprite_mix);
    opts.soldier_detail = env_f("PTG_HD_SOLDIER_DETAIL", opts.soldier_detail);
    opts.soldier_clamp = env_f("PTG_HD_SOLDIER_CLAMP", opts.soldier_clamp);
    let count_only = std::env::var("PTG_HD_MODE").map(|m| m != "run").unwrap_or(true);
    let p = run(&pak, &db, &opts, count_only).expect("HD pipeline");
    println!("wrote {} HD frames; {}/{} frames done", p.written, p.frames_done, p.frames_total);
}
